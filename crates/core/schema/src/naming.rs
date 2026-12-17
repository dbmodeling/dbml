//! Nomes de constraint estáveis, derivados do conteúdo (tabelas e colunas) e não da posição no
//! documento. É a única fonte desses nomes: export SQL, migração e drift usam estas funções.

use crate::{IndexColumn, IndexDef, Ref, Table};

/// Limite de bytes de um identificador: o menor entre os dialetos suportados (PostgreSQL, 63).
pub const MAX_IDENT_BYTES: usize = 63;

const FK_PREFIX: &str = "fk";
const INDEX_PREFIX: &str = "idx";
const UNIQUE_PREFIX: &str = "uq";
const CHECK_PREFIX: &str = "chk";
/// Prefixo do check que restringe uma coluna aos valores de um enum (dialetos sem enum nativo).
const ENUM_CHECK_PREFIX: &str = "enum";
/// Separa o nome do enum do nome `<tabela>_<coluna>` no check de enum.
const ENUM_CHECK_SEPARATOR: &str = "__";
/// Largura do hash hexadecimal que substitui o trecho cortado de um nome longo demais.
const HASH_HEX_LEN: usize = 8;

const FNV_OFFSET: u32 = 0x811c_9dc5;
const FNV_PRIME: u32 = 0x0100_0193;

fn explicit(name: Option<&str>) -> Option<String> {
    name.map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
}

/// Troca tudo que não é letra, dígito ou `_` por um único `_` (expressões, pontos, espaços).
fn slug(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    for ch in part.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_end_matches('_');
    if trimmed.is_empty() {
        out
    } else {
        trimmed.to_owned()
    }
}

/// Hash FNV-1a: estável entre versões e plataformas, ao contrário do `DefaultHasher`.
fn fnv1a(s: &str) -> u32 {
    s.bytes().fold(FNV_OFFSET, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(FNV_PRIME)
    })
}

/// Junta as partes com `_` e, se passar de [`MAX_IDENT_BYTES`], corta e acrescenta um hash do
/// nome inteiro, para que dois nomes longos não virem o mesmo identificador.
fn join(prefix: &str, parts: &[&str]) -> String {
    let mut name = prefix.to_owned();
    for part in parts {
        name.push('_');
        name.push_str(&slug(part));
    }
    shorten(name)
}

/// Corta `name` em [`MAX_IDENT_BYTES`], com o hash do nome inteiro no fim, quando passa do limite.
fn shorten(mut name: String) -> String {
    if name.len() <= MAX_IDENT_BYTES {
        return name;
    }
    let mut cut = MAX_IDENT_BYTES - HASH_HEX_LEN - 1;
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    let hash = fnv1a(&name);
    name.truncate(cut);
    format!("{name}_{hash:0HASH_HEX_LEN$x}")
}

/// Nome da FK: o declarado na `Ref` ou `fk_<filho>_<colunas>_<pai>`.
#[must_use]
pub fn foreign_key_name(r: &Ref) -> String {
    explicit(r.name.as_deref()).unwrap_or_else(|| {
        let (child, parent) = r.child_parent();
        let mut parts = vec![child.table.as_str()];
        parts.extend(child.cols());
        parts.push(&parent.table);
        join(FK_PREFIX, &parts)
    })
}

/// Nome do índice: o declarado ou `idx_<tabela>_<colunas>` (`uq_...` quando único).
#[must_use]
pub fn index_name(table: &str, index: &IndexDef) -> String {
    explicit(index.name.as_deref()).unwrap_or_else(|| {
        let prefix = if index.unique {
            UNIQUE_PREFIX
        } else {
            INDEX_PREFIX
        };
        let mut parts = vec![table];
        parts.extend(index.columns.iter().map(|c| match c {
            IndexColumn::Column(s) | IndexColumn::Expression(s) => s.as_str(),
        }));
        join(prefix, &parts)
    })
}

/// Nomes de todos os índices de `table`, na ordem do documento. Dois índices anônimos sobre as
/// mesmas colunas recebem sufixo numérico, pois o nome derivado seria igual.
#[must_use]
pub fn index_names(table: &Table) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(table.indexes.len());
    for ix in &table.indexes {
        let base = index_name(&table.name, ix);
        let mut name = base.clone();
        let mut n = 2;
        while names.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        names.push(name);
    }
    names
}

/// Nome da constraint de uma coluna `[unique]`.
#[must_use]
pub fn unique_name(table: &str, column: &str) -> String {
    join(UNIQUE_PREFIX, &[table, column])
}

/// Nome da constraint `CHECK` de uma coluna (uma só por coluna).
#[must_use]
pub fn check_name(table: &str, column: &str) -> String {
    join(CHECK_PREFIX, &[table, column])
}

/// Nome do `CHECK` que faz o papel do enum `enum_name` numa coluna: `enum_<enum>__<tabela>_<coluna>`.
///
/// Fora do Postgres o enum vira texto com check; levar o nome dele no da constraint é o que o
/// importador de SQL lê de volta. O trecho da tabela e da coluna mantém o nome único, pois no SQL
/// Server e no Oracle ele vale para o schema inteiro.
#[must_use]
pub fn enum_check_name(enum_name: &str, table: &str, column: &str) -> String {
    shorten(format!(
        "{ENUM_CHECK_PREFIX}_{}{ENUM_CHECK_SEPARATOR}{}_{}",
        slug(enum_name),
        slug(table),
        slug(column)
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::{Endpoint, RefKind};

    fn endpoint(table: &str, cols: &[&str]) -> Endpoint {
        Endpoint {
            schema: None,
            table: table.into(),
            column: cols.first().copied().unwrap_or_default().into(),
            columns: cols.iter().map(|c| (*c).to_owned()).collect(),
        }
    }

    #[test]
    fn foreign_key_name_ignores_direction_and_prefers_the_explicit_one() {
        let posts = endpoint("posts", &["user_id"]);
        let users = endpoint("users", &["id"]);
        let forward = Ref {
            from: posts.clone(),
            to: users.clone(),
            kind: RefKind::ManyToOne,
            ..Ref::default()
        };
        let backward = Ref {
            from: users,
            to: posts,
            kind: RefKind::OneToMany,
            ..Ref::default()
        };
        assert_eq!(foreign_key_name(&forward), "fk_posts_user_id_users");
        assert_eq!(foreign_key_name(&backward), "fk_posts_user_id_users");
        let named = Ref {
            name: Some("autor".into()),
            ..forward
        };
        assert_eq!(foreign_key_name(&named), "autor");
    }

    #[test]
    fn index_names_come_from_columns_and_never_collide() {
        let ix = |unique, cols: &[&str]| IndexDef {
            columns: cols
                .iter()
                .map(|c| IndexColumn::Column((*c).into()))
                .collect(),
            unique,
            ..IndexDef::default()
        };
        let table = Table {
            name: "users".into(),
            indexes: vec![
                ix(false, &["a", "b"]),
                ix(true, &["a"]),
                ix(false, &["a", "b"]),
                IndexDef {
                    columns: vec![IndexColumn::Expression("lower(email)".into())],
                    ..IndexDef::default()
                },
            ],
            ..Table::default()
        };
        assert_eq!(
            index_names(&table),
            [
                "idx_users_a_b",
                "uq_users_a",
                "idx_users_a_b_2",
                "idx_users_lower_email"
            ]
        );
    }

    #[test]
    fn enum_check_name_carries_the_enum_and_stays_unique_per_column() {
        assert_eq!(
            enum_check_name("order_status", "orders", "status"),
            "enum_order_status__orders_status"
        );
        assert_ne!(
            enum_check_name("order_status", "orders", "status"),
            enum_check_name("order_status", "returns", "status")
        );
        assert!(enum_check_name(&"e".repeat(80), "t", "c").len() <= MAX_IDENT_BYTES);
    }

    #[test]
    fn long_names_are_cut_with_a_hash_that_keeps_them_distinct() {
        let long = "tabela_com_um_nome_realmente_muito_comprido_ção";
        let a = unique_name(long, "coluna_igualmente_comprida_um");
        let b = unique_name(long, "coluna_igualmente_comprida_dois");
        assert!(a.len() <= MAX_IDENT_BYTES, "{a}");
        assert_ne!(a, b);
    }
}
