//! Sidecar de layout (`<arquivo>.dbml.layout.json`) e escrita atômica: posições e arestas.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::constants::{
    SIDECAR_DETAIL, SIDECAR_GROUP_COLLAPSED, SIDECAR_GROUPS, SIDECAR_SHOW_LINEAGE,
};

/// Atomically writes `content` to `path` via a unique temporary file and rename.
pub fn atomic_write_sync(path: &Path, content: &str) -> std::io::Result<()> {
    atomic_write_bytes(path, content.as_bytes())
}

/// Como [`atomic_write_sync`], para dados binários (exports PNG/JPEG). Delega à crate
/// compartilhada `atomic-write` (preserva symlinks, permissões e faz `fsync`).
pub fn atomic_write_bytes(path: &Path, content: &[u8]) -> std::io::Result<()> {
    atomic_write::atomic_write(path, content)
}

/// Sidecar de layout ao lado do arquivo: `<arquivo>.dbml.layout.json` (mesmo da CLI web e VS Code).
fn sidecar_path(dbml: &Path) -> PathBuf {
    let mut s = dbml.as_os_str().to_owned();
    s.push(".layout.json");
    PathBuf::from(s)
}

/// Leitura-modificação-gravação do sidecar (`edges` na UI, `tables` em segundo plano) não pode
/// se intercalar dentro do processo.
static SIDECAR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Posições do sidecar (`tables: { nome: {x, y} }`, mesmo formato da CLI web e do VS Code; enums
/// usam a chave `enum:<nome>`). Ausente ou ilegível = vazio, e o auto-layout decide.
pub fn load_positions(dbml: &Path) -> std::collections::HashMap<String, (f32, f32)> {
    let Some(v) = std::fs::read_to_string(sidecar_path(dbml))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    else {
        return std::collections::HashMap::new();
    };
    v.get("tables")
        .and_then(|t| t.as_object())
        .map(|tables| {
            tables
                .iter()
                .filter_map(|(k, p)| {
                    Some((
                        k.clone(),
                        (p.get("x")?.as_f64()? as f32, p.get("y")?.as_f64()? as f32),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Grava `tables` no sidecar preservando as demais chaves (`edges`, `viewport`, `colors`...) e
/// as entradas de tabelas que não estão em `pos`. Sidecar existente que não é um objeto JSON não
/// é sobrescrito (erro). Escrita atômica.
pub fn save_positions(
    dbml: &Path,
    pos: &std::collections::HashMap<String, (f32, f32)>,
) -> std::io::Result<()> {
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let p = sidecar_path(dbml);
    let mut v = match std::fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).map_err(std::io::Error::other)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if pos.is_empty() {
                return Ok(());
            }
            serde_json::Value::Object(serde_json::Map::new())
        }
        Err(e) => return Err(e),
    };
    let obj = v.as_object_mut().ok_or_else(|| {
        std::io::Error::other(crate::i18n::t("sidecar de layout não é um objeto JSON"))
    })?;
    let tables = obj
        .entry("tables")
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    if !tables.is_object() {
        *tables = serde_json::Value::Object(serde_json::Map::new());
    }
    let Some(tables) = tables.as_object_mut() else {
        return Err(std::io::Error::other(crate::i18n::t(
            "sidecar de layout não é um objeto JSON",
        )));
    };
    let round = |n: f32| (f64::from(n) * 100.0).round() / 100.0;
    for (name, &(x, y)) in pos {
        let entry = tables
            .entry(name.clone())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !entry.is_object() {
            *entry = serde_json::Value::Object(serde_json::Map::new());
        }
        if let Some(entry) = entry.as_object_mut() {
            entry.insert("x".into(), serde_json::json!(round(x)));
            entry.insert("y".into(), serde_json::json!(round(y)));
        }
    }
    let json = serde_json::to_string_pretty(&v).map_err(std::io::Error::other)?;
    atomic_write_sync(&p, &json)
}

/// Estilo do layout no sidecar (`colors` de tabela e `groups` com `color`/`collapsed`, mesmo
/// formato do Web e do VS Code), num snapshot só com esses campos. Ausente ou ilegível = vazio.
pub fn load_style(dbml: &Path) -> collab::SidecarLayoutSnapshot {
    let Some(v) = std::fs::read_to_string(sidecar_path(dbml))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    else {
        return collab::SidecarLayoutSnapshot::default();
    };
    let field = |key: &str| v.get(key).cloned().unwrap_or(serde_json::Value::Null);
    collab::SidecarLayoutSnapshot {
        tables: BTreeMap::new(),
        colors: serde_json::from_value(field("colors")).unwrap_or_default(),
        groups: serde_json::from_value(field("groups")).unwrap_or_default(),
        detail: serde_json::from_value(field(SIDECAR_DETAIL)).unwrap_or_default(),
    }
}

/// Grava `colors` e `groups` de `style` no sidecar (vazios removem a chave), preservando as
/// demais chaves. Sidecar existente que não é objeto JSON não é sobrescrito (erro).
pub fn save_style(dbml: &Path, style: &collab::SidecarLayoutSnapshot) -> std::io::Result<()> {
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let p = sidecar_path(dbml);
    let empty = style.colors.is_empty() && style.groups.is_empty() && style.detail.is_empty();
    let mut v = match std::fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).map_err(std::io::Error::other)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if empty {
                return Ok(());
            }
            serde_json::Value::Object(serde_json::Map::new())
        }
        Err(e) => return Err(e),
    };
    let obj = v.as_object_mut().ok_or_else(|| {
        std::io::Error::other(crate::i18n::t("sidecar de layout não é um objeto JSON"))
    })?;
    for (key, value) in [
        (
            "colors",
            (!style.colors.is_empty())
                .then(|| serde_json::to_value(&style.colors))
                .transpose(),
        ),
        (
            "groups",
            (!style.groups.is_empty())
                .then(|| serde_json::to_value(&style.groups))
                .transpose(),
        ),
        (
            SIDECAR_DETAIL,
            (!style.detail.is_empty())
                .then(|| serde_json::to_value(&style.detail))
                .transpose(),
        ),
    ] {
        match value.map_err(std::io::Error::other)? {
            Some(value) => {
                obj.insert(key.into(), value);
            }
            None => {
                obj.remove(key);
            }
        }
    }
    let json = serde_json::to_string_pretty(&v).map_err(std::io::Error::other)?;
    atomic_write_sync(&p, &json)
}

/// `edges` do sidecar; ausente ou ilegível = sem estilos.
pub fn load_edges(dbml: &Path) -> diagram_export::EdgeStyles {
    std::fs::read_to_string(sidecar_path(dbml))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|mut v| serde_json::from_value(v.get_mut("edges")?.take()).ok())
        .unwrap_or_default()
}

/// Grava `edges` no sidecar preservando as demais chaves (`tables`, `viewport`…). Sidecar
/// existente que não é um objeto JSON não é sobrescrito (erro), para não perder dados.
pub fn save_edges(dbml: &Path, edges: &diagram_export::EdgeStyles) -> std::io::Result<()> {
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let p = sidecar_path(dbml);
    let mut v = match std::fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).map_err(std::io::Error::other)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if edges.is_empty() {
                return Ok(());
            }
            serde_json::Value::Object(serde_json::Map::new())
        }
        Err(e) => return Err(e),
    };
    let obj = v.as_object_mut().ok_or_else(|| {
        std::io::Error::other(crate::i18n::t("sidecar de layout não é um objeto JSON"))
    })?;
    let sorted: BTreeMap<_, _> = edges.iter().collect();
    obj.insert(
        "edges".into(),
        serde_json::to_value(sorted).map_err(std::io::Error::other)?,
    );
    let json = serde_json::to_string_pretty(&v).map_err(std::io::Error::other)?;
    atomic_write_sync(&p, &json)
}

/// Visibilidade da linhagem no sidecar; ausente ou ilegível = visível.
pub fn load_show_lineage(dbml: &Path) -> bool {
    std::fs::read_to_string(sidecar_path(dbml))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get(SIDECAR_SHOW_LINEAGE)?.as_bool())
        .unwrap_or(true)
}

/// Grava a visibilidade da linhagem preservando as demais chaves. Visível é o padrão e não ocupa
/// o sidecar. Sidecar existente que não é um objeto JSON não é sobrescrito (erro).
pub fn save_show_lineage(dbml: &Path, visible: bool) -> std::io::Result<()> {
    if load_show_lineage(dbml) == visible {
        return Ok(());
    }
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let p = sidecar_path(dbml);
    let mut v = match std::fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).map_err(std::io::Error::other)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            serde_json::Value::Object(serde_json::Map::new())
        }
        Err(e) => return Err(e),
    };
    let obj = v.as_object_mut().ok_or_else(|| {
        std::io::Error::other(crate::i18n::t("sidecar de layout não é um objeto JSON"))
    })?;
    if visible {
        obj.remove(SIDECAR_SHOW_LINEAGE);
    } else {
        obj.insert(SIDECAR_SHOW_LINEAGE.into(), serde_json::Value::Bool(false));
    }
    let json = serde_json::to_string_pretty(&v).map_err(std::io::Error::other)?;
    atomic_write_sync(&p, &json)
}

/// `detail` do sidecar: padrão do diagrama + overrides por tabela (`DetailConfig`).
/// Aceita tanto o formato canônico `{ default, tables }` quanto o legado `{ tabela: nível }`.
pub fn load_detail(dbml: &Path) -> schema::DetailConfig {
    std::fs::read_to_string(sidecar_path(dbml))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| serde_json::from_value(v.get(SIDECAR_DETAIL)?.clone()).ok())
        .unwrap_or_default()
}

/// Grava `detail` preservando as demais chaves; quando vazio, a chave sai. Sidecar
/// existente que não é um objeto JSON não é sobrescrito (erro).
pub fn save_detail(dbml: &Path, detail: &schema::DetailConfig) -> std::io::Result<()> {
    let mut normalized = detail.clone();
    normalized.normalize();
    if load_detail(dbml) == normalized {
        return Ok(());
    }
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let p = sidecar_path(dbml);
    let mut v = match std::fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).map_err(std::io::Error::other)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            serde_json::Value::Object(serde_json::Map::new())
        }
        Err(e) => return Err(e),
    };
    let obj = v.as_object_mut().ok_or_else(|| {
        std::io::Error::other(crate::i18n::t("sidecar de layout não é um objeto JSON"))
    })?;
    if normalized.is_empty() {
        obj.remove(SIDECAR_DETAIL);
    } else {
        obj.insert(
            SIDECAR_DETAIL.into(),
            serde_json::to_value(&normalized).map_err(std::io::Error::other)?,
        );
    }
    let json = serde_json::to_string_pretty(&v).map_err(std::io::Error::other)?;
    atomic_write_sync(&p, &json)
}

/// Grupos recolhidos do sidecar (`groups.<nome>.collapsed == true`). Ausente, ilegível ou
/// `false` = expandido. Nomes de grupos que não existem no `.dbml` não são filtrados aqui.
pub fn load_collapsed_groups(dbml: &Path) -> std::collections::BTreeSet<String> {
    std::fs::read_to_string(sidecar_path(dbml))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| {
            let groups = v.get(SIDECAR_GROUPS)?.as_object()?;
            Some(
                groups
                    .iter()
                    .filter(|(_, g)| {
                        g.get(SIDECAR_GROUP_COLLAPSED)
                            .and_then(serde_json::Value::as_bool)
                            == Some(true)
                    })
                    .map(|(name, _)| name.clone())
                    .collect(),
            )
        })
        .unwrap_or_default()
}

/// Grava `collapsed: true` dos grupos em `collapsed`, preservando `color` e as demais chaves.
/// `collapsed: false` não é gravado; a entrada que fica sem campos some, e `groups` vazio sai do
/// arquivo. O `.dbml` nunca é tocado. Sidecar existente que não é um objeto JSON não é
/// sobrescrito (erro).
pub fn save_collapsed_groups(
    dbml: &Path,
    collapsed: &std::collections::BTreeSet<String>,
) -> std::io::Result<()> {
    if load_collapsed_groups(dbml) == *collapsed {
        return Ok(());
    }
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let p = sidecar_path(dbml);
    let mut v = match std::fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).map_err(std::io::Error::other)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            serde_json::Value::Object(serde_json::Map::new())
        }
        Err(e) => return Err(e),
    };
    let obj = v.as_object_mut().ok_or_else(|| {
        std::io::Error::other(crate::i18n::t("sidecar de layout não é um objeto JSON"))
    })?;
    let mut groups = match obj.remove(SIDECAR_GROUPS) {
        Some(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    for name in collapsed {
        let entry = groups
            .entry(name.clone())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !entry.is_object() {
            *entry = serde_json::Value::Object(serde_json::Map::new());
        }
        if let Some(entry) = entry.as_object_mut() {
            entry.insert(
                SIDECAR_GROUP_COLLAPSED.into(),
                serde_json::Value::Bool(true),
            );
        }
    }
    for (name, entry) in &mut groups {
        if !collapsed.contains(name)
            && let Some(entry) = entry.as_object_mut()
        {
            entry.remove(SIDECAR_GROUP_COLLAPSED);
        }
    }
    groups.retain(|_, entry| entry.as_object().is_none_or(|e| !e.is_empty()));
    if !groups.is_empty() {
        obj.insert(SIDECAR_GROUPS.into(), serde_json::Value::Object(groups));
    }
    let json = serde_json::to_string_pretty(&v).map_err(std::io::Error::other)?;
    atomic_write_sync(&p, &json)
}
