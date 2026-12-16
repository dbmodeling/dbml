use super::*;

#[cfg(unix)]
#[test]
fn atomic_write_preserves_permissions_and_symlinks() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = std::env::temp_dir().join(format!("dbm-atomic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("target.dbml");
    let link = dir.join("link.dbml");
    std::fs::write(&target, "before").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&target, &link).unwrap();
    super::atomic_write_sync(&link, "after").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "after");
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn atomic_write_bytes_replaces_content_without_leaving_temp_files() {
    let dir = std::env::temp_dir().join(format!("dbm-atomic-bytes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("export.png");
    std::fs::write(&target, b"old").unwrap();
    atomic_write_bytes(&target, &[0x89, b'P', b'N', b'G', 0, 255]).unwrap();
    assert_eq!(
        std::fs::read(&target).unwrap(),
        [0x89, b'P', b'N', b'G', 0, 255]
    );
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "temporários sobrando: {leftovers:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn atomic_write_failure_keeps_original_and_cleans_temp() {
    let dir = std::env::temp_dir().join(format!("dbm-atomic-fail-{}", std::process::id()));
    let target = dir.join("dest");
    std::fs::create_dir_all(target.join("child")).unwrap();
    // rename de arquivo sobre diretório não vazio falha: nada pode ficar para trás
    assert!(atomic_write_sync(&target, "x").is_err());
    assert!(target.join("child").is_dir());
    let entries = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .count();
    assert_eq!(entries, 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn roundtrip_session_state() {
    let dir = std::env::temp_dir().join(format!("dbm_session_test_{}", std::process::id()));
    let file = dir.join("session.json");
    let mut viewports = BTreeMap::new();
    viewports.insert(
        PathBuf::from("/tmp/a.dbml"),
        ViewportState {
            zoom: 1.25,
            pan_x: 40.0,
            pan_y: -15.0,
        },
    );
    let state = SessionState {
        version: 1,
        project_dir: Some(PathBuf::from("/tmp/project")),
        open_tabs: vec![PathBuf::from("/tmp/a.dbml"), PathBuf::from("/tmp/b.dbml")],
        active_file: Some(PathBuf::from("/tmp/b.dbml")),
        pane: Some("files".to_string()),
        editor_open: Some(true),
        code_view: Some(false),
        recent: vec![RecentFile {
            path: PathBuf::from("/tmp/a.dbml"),
            tables: 3,
            at: 1_700_000_000,
        }],
        viewports,
    };
    save_to(&file, &state);
    let loaded = load_from(&file);
    assert_eq!(loaded, state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn edges_roundtrip_in_sidecar_preserving_other_keys() {
    let dir = std::env::temp_dir().join(format!("dbm_sidecar_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let dbml = dir.join("s.dbml");
    let side = dir.join("s.dbml.layout.json");
    let _ = std::fs::remove_file(&side);
    // sem arquivo e sem estilos: não cria sidecar vazio
    save_edges(&dbml, &diagram_export::EdgeStyles::new()).unwrap();
    assert!(!side.exists());
    std::fs::write(&side, r#"{"tables":{"a":{"x":1,"y":2}},"extra":true}"#).unwrap();
    let edges = diagram_export::EdgeStyles::from([
        (
            "a.id->b.id".to_string(),
            diagram_export::EdgeStyle {
                straight: true,
                ..Default::default()
            },
        ),
        (
            "b.x->a.id".to_string(),
            diagram_export::EdgeStyle {
                straight: false,
                dx: 40.0,
                dy: -25.0,
            },
        ),
    ]);
    save_edges(&dbml, &edges).unwrap();
    assert_eq!(load_edges(&dbml), edges);
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&side).unwrap()).unwrap();
    assert_eq!(v["tables"]["a"]["x"], 1);
    assert_eq!(v["extra"], true);
    assert_eq!(
        v["edges"]["a.id->b.id"],
        serde_json::json!({ "straight": true })
    );
    assert_eq!(
        v["edges"]["b.x->a.id"],
        serde_json::json!({ "dx": 40.0, "dy": -25.0 })
    );
    // sidecar corrompido não é sobrescrito
    std::fs::write(&side, "{oops").unwrap();
    assert!(save_edges(&dbml, &edges).is_err());
    assert_eq!(std::fs::read_to_string(&side).unwrap(), "{oops");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn positions_roundtrip_in_sidecar_preserving_other_keys() {
    let dir = std::env::temp_dir().join(format!("dbm_positions_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dbml = dir.join("p.dbml");
    let side = dir.join("p.dbml.layout.json");
    assert!(load_positions(&dbml).is_empty());
    // sem sidecar e sem posições: não cria arquivo
    save_positions(&dbml, &std::collections::HashMap::new()).unwrap();
    assert!(!side.exists());
    std::fs::write(
        &side,
        r##"{"version":1,"tables":{"old":{"x":1,"y":2,"color":"#fff"},"users":{"x":0,"y":0}},"viewport":{"zoom":2,"pan_x":1,"pan_y":2},"edges":{"a.id->b.id":{"straight":true}}}"##,
    )
    .unwrap();
    let pos = std::collections::HashMap::from([
        ("users".to_string(), (120.126_f32, -40.0_f32)),
        ("enum:status".to_string(), (10.0, 20.5)),
    ]);
    save_positions(&dbml, &pos).unwrap();
    let loaded = load_positions(&dbml);
    assert_eq!(loaded["users"], (120.13, -40.0));
    assert_eq!(loaded["enum:status"], (10.0, 20.5));
    // tabela que não está em `pos` permanece, com as demais propriedades
    assert_eq!(loaded["old"], (1.0, 2.0));
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&side).unwrap()).unwrap();
    assert_eq!(v["tables"]["old"]["color"], "#fff");
    assert_eq!(v["viewport"]["zoom"], 2);
    assert_eq!(v["edges"]["a.id->b.id"]["straight"], true);
    // sidecar corrompido não é sobrescrito
    std::fs::write(&side, "{oops").unwrap();
    assert!(save_positions(&dbml, &pos).is_err());
    assert_eq!(std::fs::read_to_string(&side).unwrap(), "{oops");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_or_corrupted_file_falls_back_to_default() {
    let missing = std::env::temp_dir().join("dbm_nonexistent_session_12345.json");
    assert_eq!(load_from(&missing), SessionState::default());

    let dir = std::env::temp_dir().join(format!("dbm_corrupt_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let corrupt = dir.join("session.json");
    std::fs::write(&corrupt, "{not valid json").unwrap();
    assert_eq!(load_from(&corrupt), SessionState::default());
    // o arquivo ilegível é preservado em .bak antes de ser substituído
    assert_eq!(
        std::fs::read_to_string(dir.join("session.json.bak")).unwrap(),
        "{not valid json"
    );
    assert!(
        take_notices()
            .iter()
            .any(|n| n.contains("session.json.bak"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn recent(name: &str) -> RecentFile {
    RecentFile {
        path: PathBuf::from(name),
        tables: 1,
        at: 0,
    }
}

#[test]
fn recent_dedupes_orders_and_caps() {
    let mut list = Vec::new();
    for i in 0..10 {
        push_recent(&mut list, recent(&format!("/f{i}.dbml")));
    }
    assert_eq!(list.len(), MAX_RECENT);
    assert_eq!(list[0].path, PathBuf::from("/f9.dbml"));
    // reabrir um antigo move para o topo, sem duplicar
    push_recent(&mut list, recent("/f5.dbml"));
    assert_eq!(list.len(), MAX_RECENT);
    assert_eq!(list[0].path, PathBuf::from("/f5.dbml"));
    assert_eq!(list.iter().filter(|r| r.path == list[0].path).count(), 1);
}

#[test]
fn relative_time_text() {
    let now = 1_000_000_000;
    assert_eq!(ago(now - 10, now), "agora");
    assert_eq!(ago(now - 300, now), "há 5 min");
    assert_eq!(ago(now - 7200, now), "há 2 h");
    assert_eq!(ago(now - 100_000, now), "ontem");
    // 2026-03-05 01:00 UTC
    assert_eq!(ago(20_517 * 86_400 + 3600, now + 20_517 * 86_400), "mar 5");
}

#[test]
fn short_dir_uses_tilde() {
    let home = Path::new("/home/u");
    assert_eq!(short_dir(Path::new("/home/u/p/db"), Some(home)), "~/p/db");
    assert_eq!(short_dir(Path::new("/home/u"), Some(home)), "~");
    assert_eq!(short_dir(Path::new("/srv/db"), Some(home)), "/srv/db");
}

#[test]
fn prune_missing_removes_deleted_viewport_files() {
    let dir = std::env::temp_dir().join(format!("dbm_prune_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let existing = dir.join("exists.dbml");
    let missing = dir.join("deleted.dbml");
    std::fs::write(&existing, "Table a { id int }").unwrap();
    let vp = ViewportState {
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
    };
    let mut state = SessionState::default();
    state.viewports.insert(existing.clone(), vp.clone());
    state.viewports.insert(missing.clone(), vp);
    state.prune_missing();
    assert!(state.viewports.contains_key(&existing));
    assert!(!state.viewports.contains_key(&missing));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn style_roundtrips_in_sidecar_preserving_other_keys() {
    let dir = std::env::temp_dir().join(format!("dbm_style_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dbml = dir.join("s.dbml");
    let side = dir.join("s.dbml.layout.json");
    assert_eq!(load_style(&dbml), collab::SidecarLayoutSnapshot::default());
    // sem sidecar e sem estilo: não cria arquivo
    save_style(&dbml, &collab::SidecarLayoutSnapshot::default()).unwrap();
    assert!(!side.exists());
    std::fs::write(&side, r#"{"tables":{"a":{"x":1,"y":2}},"edges":{}}"#).unwrap();
    let mut style = collab::SidecarLayoutSnapshot::default();
    style.colors.insert("a".into(), "#ff0000".into());
    style.groups.insert(
        "g".into(),
        collab::GroupLayout {
            color: Some("#00ff00".into()),
            collapsed: true,
        },
    );
    save_style(&dbml, &style).unwrap();
    assert_eq!(load_style(&dbml), style);
    assert_eq!(load_positions(&dbml)["a"], (1.0, 2.0));
    // estilo vazio remove as chaves
    save_style(&dbml, &collab::SidecarLayoutSnapshot::default()).unwrap();
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&side).unwrap()).unwrap();
    assert!(v.get("colors").is_none() && v.get("groups").is_none());
    assert!(v.get("edges").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lineage_visibility_roundtrips_in_the_sidecar() {
    let dir = std::env::temp_dir().join(format!("dbm_lineage_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dbml = dir.join("a.dbml");
    let sidecar = dir.join("a.dbml.layout.json");
    assert!(super::load_show_lineage(&dbml));
    super::save_show_lineage(&dbml, true).unwrap();
    assert!(!sidecar.exists());
    std::fs::write(&sidecar, r#"{"viewport":{"zoom":2}}"#).unwrap();
    super::save_show_lineage(&dbml, false).unwrap();
    assert!(!super::load_show_lineage(&dbml));
    super::save_show_lineage(&dbml, true).unwrap();
    assert!(super::load_show_lineage(&dbml));
    assert!(
        std::fs::read_to_string(&sidecar)
            .unwrap()
            .contains("viewport")
    );
}

#[test]
fn detail_levels_roundtrip_and_keep_the_other_keys() {
    use schema::{DetailConfig, DetailLevel, DetailLevels};
    let dir = tempfile::tempdir().unwrap();
    let dbml = dir.path().join("s.dbml");
    let side = dir.path().join("s.dbml.layout.json");
    let read = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&side).unwrap()).unwrap()
    };
    save_detail(&dbml, &DetailConfig::default()).unwrap();
    assert!(!side.exists(), "sem tabela recolhida não cria o sidecar");

    // Formato legado (mapa plano com aliases keys/header) continua sendo lido
    std::fs::write(
        &side,
        r#"{"viewport":{"zoom":2},"tables":{"a":{"x":1,"y":2}},
            "detail":{"a":"keys","app.b":"header","c":"full","d":"tudo","e":3}}"#,
    )
    .unwrap();
    let levels = load_detail(&dbml);
    assert_eq!(
        levels,
        DetailConfig {
            default: DetailLevel::Full,
            tables: DetailLevels::from([
                ("a".into(), DetailLevel::Keys),
                ("app.b".into(), DetailLevel::Header),
            ]),
        }
    );

    // Gravação usa o formato canônico `{ default, tables }` com `keys_only`/`collapsed`
    let canonical = DetailConfig {
        default: DetailLevel::Keys,
        tables: DetailLevels::from([("a".into(), DetailLevel::Header)]),
    };
    save_detail(&dbml, &canonical).unwrap();
    let v = read();
    assert_eq!(
        v["detail"],
        serde_json::json!({"default": "keys_only", "tables": {"a": "collapsed"}})
    );
    assert_eq!(load_detail(&dbml), canonical);
    assert_eq!(v["viewport"]["zoom"], 2);
    assert_eq!(v["tables"]["a"]["x"], 1);

    save_detail(&dbml, &DetailConfig::default()).unwrap();
    assert_eq!(read().get("detail"), None);
    assert_eq!(read()["viewport"]["zoom"], 2);

    std::fs::write(&side, "[]").unwrap();
    assert!(save_detail(&dbml, &levels).is_err());
    assert_eq!(std::fs::read_to_string(&side).unwrap(), "[]");
}

#[test]
fn collapsed_groups_roundtrip_keep_color_and_other_keys() {
    use std::collections::BTreeSet;
    let dir = tempfile::tempdir().unwrap();
    let dbml = dir.path().join("s.dbml");
    let side = dir.path().join("s.dbml.layout.json");
    let read = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&side).unwrap()).unwrap()
    };
    let set =
        |names: &[&str]| -> BTreeSet<String> { names.iter().map(|n| (*n).to_string()).collect() };

    save_collapsed_groups(&dbml, &BTreeSet::new()).unwrap();
    assert!(!side.exists(), "sem grupo recolhido não cria o sidecar");

    // sidecar existente com `collapsed: true` abre recolhido; `false` e desconhecidos não contam
    std::fs::write(
        &side,
        r##"{"viewport":{"zoom":2},"groups":{
            "core":{"color":"#22c55e","collapsed":true},
            "pay":{"collapsed":true},
            "off":{"collapsed":false},
            "tinto":{"color":"#ef4444"}}}"##,
    )
    .unwrap();
    assert_eq!(load_collapsed_groups(&dbml), set(&["core", "pay"]));

    // gravar preserva a cor e as outras chaves; entrada vazia some; `collapsed: false` não é gravado
    save_collapsed_groups(&dbml, &set(&["core", "novo"])).unwrap();
    let v = read();
    assert_eq!(
        v["groups"]["core"],
        serde_json::json!({"color": "#22c55e", "collapsed": true})
    );
    assert_eq!(v["groups"]["novo"], serde_json::json!({"collapsed": true}));
    assert_eq!(
        v["groups"]["tinto"],
        serde_json::json!({"color": "#ef4444"})
    );
    assert!(
        v["groups"].get("pay").is_none(),
        "grupo sem cor nem recolhimento some"
    );
    assert!(v["groups"].get("off").is_none());
    assert_eq!(v["viewport"]["zoom"], 2);
    assert_eq!(load_collapsed_groups(&dbml), set(&["core", "novo"]));

    // expandir tudo: a cor fica; sem nada, a chave `groups` sai
    save_collapsed_groups(&dbml, &BTreeSet::new()).unwrap();
    assert_eq!(
        read()["groups"],
        serde_json::json!({"core": {"color": "#22c55e"}, "tinto": {"color": "#ef4444"}})
    );
    std::fs::write(&side, r#"{"groups":{"a":{"collapsed":true}},"tables":{}}"#).unwrap();
    save_collapsed_groups(&dbml, &BTreeSet::new()).unwrap();
    assert!(read().get("groups").is_none());

    std::fs::write(&side, "[]").unwrap();
    assert!(save_collapsed_groups(&dbml, &set(&["a"])).is_err());
    assert_eq!(std::fs::read_to_string(&side).unwrap(), "[]");
}

#[test]
fn collapsing_a_group_never_touches_the_dbml_text() {
    use std::collections::BTreeSet;
    let dir = tempfile::tempdir().unwrap();
    let dbml = dir.path().join("s.dbml");
    let text = "Table a { id int }\nTableGroup core { a }\n";
    std::fs::write(&dbml, text).unwrap();
    save_collapsed_groups(&dbml, &BTreeSet::from(["core".to_string()])).unwrap();
    save_collapsed_groups(&dbml, &BTreeSet::new()).unwrap();
    assert_eq!(std::fs::read_to_string(&dbml).unwrap(), text);
}

#[test]
fn contrato_sidecar_v1_preserva_chaves_desconhecidas_e_ordem_deterministica() {
    use schema::{DetailConfig, DetailLevel, DetailLevels};
    let dir = tempfile::tempdir().unwrap();
    let dbml = dir.path().join("schema.dbml");
    let side = dir.path().join("schema.dbml.layout.json");
    std::fs::write(
        &side,
        r##"{
  "version": 1,
  "tables": { "public.users": { "x": 120, "y": 80 } },
  "colors": { "public.users": "#589aed" },
  "groups": { "auth": { "color": "#4eb068", "collapsed": false } },
  "show_lineage": false,
  "viewport": { "zoom": 1.0, "pan_x": 60, "pan_y": 60 },
  "x_future": { "ok": true }
}"##,
    )
    .unwrap();

    let cfg = DetailConfig {
        default: DetailLevel::Keys,
        tables: DetailLevels::from([
            ("z_audit".into(), DetailLevel::Header),
            ("a_users".into(), DetailLevel::Full),
        ]),
    };
    save_detail(&dbml, &cfg).unwrap();

    let raw = std::fs::read_to_string(&side).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["x_future"]["ok"], true);
    assert_eq!(v["show_lineage"], false);
    assert_eq!(v["colors"]["public.users"], "#589aed");
    assert_eq!(load_detail(&dbml), cfg);

    // Ordem determinística das chaves em detail.tables (`a_users` antes de `z_audit`)
    let pos_a = raw.find("\"a_users\"").unwrap();
    let pos_z = raw.find("\"z_audit\"").unwrap();
    assert!(pos_a < pos_z);
}
