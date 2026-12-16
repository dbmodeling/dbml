//! Cena com grupos recolhidos (#196): blocos, ligações agrupadas, rotas e auto-layout.

use crate::session::SessionCore;
use crate::types::{GroupedLinkKind, NodeKind, SceneGeometry};
use crate::{
    NodeCoordinate, auto_layout_schema, auto_layout_schema_collapsed, compute_scene_collapsed,
    compute_scene_internal, route_edges_collapsed, route_edges_internal,
};
use layout::{CARD_W, GROUP_BLOCK_H, GROUP_BLOCK_W, card_h};
use std::collections::{HashMap, HashSet};

/// Grupo `nucleo` com `users` e `posts`; `logs` fica de fora, com duas relações para o grupo e uma
/// relação interna (`posts` → `users`).
const SRC: &str = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int\n}\nTable logs {\n  id int [pk]\n  user_id int\n  post_id int\n}\nTable audit {\n  id int [pk]\n  log_id int\n}\nTableGroup nucleo [color: #4ab074] {\n  users\n  posts\n}\nRef: posts.user_id > users.id\nRef: logs.user_id > users.id\nRef: logs.post_id > posts.id\nRef: audit.log_id > logs.id\n";

fn collapsed(names: &[&str]) -> HashSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn coord(x: f32, y: f32) -> NodeCoordinate {
    NodeCoordinate { x, y }
}

fn positions() -> HashMap<String, NodeCoordinate> {
    HashMap::from([
        ("users".into(), coord(0.0, 0.0)),
        ("posts".into(), coord(0.0, 300.0)),
        ("logs".into(), coord(700.0, 100.0)),
        ("audit".into(), coord(1400.0, 100.0)),
    ])
}

fn scene_with(names: &[&str]) -> SceneGeometry {
    let schema = dbml_analysis::analyze(SRC);
    compute_scene_collapsed(&schema, Some(&positions()), &collapsed(names))
}

#[test]
fn sem_recolhidos_a_cena_e_a_de_sempre_e_nao_ganha_campos() {
    let schema = dbml_analysis::analyze(SRC);
    let pos = positions();
    let a = serde_json::to_value(compute_scene_collapsed(
        &schema,
        Some(&pos),
        &HashSet::new(),
    ))
    .unwrap();
    let b = serde_json::to_value(compute_scene_internal(&schema, Some(&pos))).unwrap();
    assert_eq!(a, b);
    let obj = a.as_object().unwrap();
    assert!(!obj.contains_key("blocks") && !obj.contains_key("grouped_links"));
    assert!(
        a["tables"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t.get("collapsed_in").is_none())
    );
    // nome inexistente é ignorado
    let ghost = compute_scene_collapsed(&schema, Some(&pos), &collapsed(&["fantasma"]));
    assert_eq!(serde_json::to_value(ghost).unwrap(), b);
}

#[test]
fn grupo_recolhido_emite_bloco_e_nao_emite_moldura() {
    let scene = scene_with(&["nucleo"]);
    assert!(scene.groups.is_empty(), "o bloco substitui a moldura");
    let [block] = scene.blocks.as_slice() else {
        panic!("um bloco esperado: {:?}", scene.blocks);
    };
    assert_eq!(block.group, "nucleo");
    assert_eq!(block.count, 2);
    assert_eq!(block.tables, ["users", "posts"]);
    assert_eq!(block.color, "#4ab074");
    // canto superior esquerdo da caixa das tabelas, tamanho fixo
    assert_eq!((block.x, block.y), (0.0, 0.0));
    assert_eq!((block.w, block.h), (GROUP_BLOCK_W, GROUP_BLOCK_H));
    // as tabelas escondidas seguem nas posições (D8) e marcadas
    assert_eq!(scene.positions["posts"], coord(0.0, 300.0));
    let hidden: Vec<_> = scene
        .tables
        .iter()
        .filter(|t| t.collapsed_in.as_deref() == Some("nucleo"))
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(hidden, ["users", "posts"]);
}

#[test]
fn bloco_sem_cor_usa_a_paleta_pela_posicao_do_grupo() {
    let src = SRC.replace(" [color: #4ab074]", "");
    let schema = dbml_analysis::analyze(&src);
    let scene = compute_scene_collapsed(&schema, Some(&positions()), &collapsed(&["nucleo"]));
    assert_eq!(scene.blocks[0].color, crate::group_color(&schema, "nucleo"));
}

#[test]
fn relacoes_do_bloco_viram_uma_ligacao_com_contador() {
    let scene = scene_with(&["nucleo"]);
    // interna (posts -> users) some; logs -> users e logs -> posts viram uma ligação de contador 2;
    // audit -> logs segue como relação entre tabelas
    assert_eq!(scene.edges.len(), 1);
    assert_eq!(scene.edges[0].from_table, "audit");
    assert_eq!(scene.edges[0].to_table, "logs");
    let [link] = scene.grouped_links.as_slice() else {
        panic!("uma ligação esperada: {:?}", scene.grouped_links);
    };
    assert_eq!(link.kind, GroupedLinkKind::Relation);
    assert_eq!(link.count, 2);
    assert_eq!(link.from.kind, NodeKind::Table);
    assert_eq!(link.from.name, "logs");
    assert_eq!(link.to.kind, NodeKind::GroupBlock);
    assert_eq!(link.to.name, "nucleo");
    // a rota sai da borda esquerda de logs e chega à borda direita do bloco
    assert!((link.ax - 700.0).abs() < f32::EPSILON && link.sa < 0.0);
    assert!((link.bx - CARD_W).abs() < f32::EPSILON && link.sb > 0.0);
    assert!((link.ay - (100.0 + layout::HEADER_H / 2.0)).abs() < f32::EPSILON);
    assert!((link.by - GROUP_BLOCK_H / 2.0).abs() < f32::EPSILON);
    assert!(link.points.len() >= 2 && link.svg_path.starts_with("M "));
    // o contador fica sobre a rota
    let (lo, hi) = (link.bx.min(link.ax), link.bx.max(link.ax));
    assert!(link.label_pos.x >= lo - 1.0 && link.label_pos.x <= hi + 1.0);
}

#[test]
fn linhagem_para_o_bloco_nao_mistura_com_relacao() {
    let src = format!("{SRC}Dep: audit -> posts [color: #112233]\n");
    let schema = dbml_analysis::analyze(&src);
    let scene = compute_scene_collapsed(&schema, Some(&positions()), &collapsed(&["nucleo"]));
    assert!(scene.lineage_edges.is_empty(), "uma ponta está escondida");
    let kinds: Vec<_> = scene.grouped_links.iter().map(|l| l.kind).collect();
    assert_eq!(kinds.len(), 2);
    assert!(
        kinds.contains(&GroupedLinkKind::Relation) && kinds.contains(&GroupedLinkKind::Lineage)
    );
    let lineage = scene
        .grouped_links
        .iter()
        .find(|l| l.kind == GroupedLinkKind::Lineage)
        .unwrap();
    assert_eq!(lineage.color.as_deref(), Some("#112233"));
    // expandida, a linhagem volta a ser uma rota normal
    let expanded = compute_scene_internal(&schema, Some(&positions()));
    assert_eq!(expanded.lineage_edges.len(), 1);
}

/// Algum trecho da polilinha ortogonal atravessa o interior do retângulo?
fn crosses(points: &[NodeCoordinate], x: f32, y: f32, w: f32, h: f32) -> bool {
    points.windows(2).any(|s| {
        let (x0, x1) = (s[0].x.min(s[1].x), s[0].x.max(s[1].x));
        let (y0, y1) = (s[0].y.min(s[1].y), s[0].y.max(s[1].y));
        x1 > x && x0 < x + w && y1 > y && y0 < y + h
    })
}

#[test]
fn rotas_entre_tabelas_desviam_do_bloco() {
    // `a` e `b` ficam dos dois lados do bloco, na mesma altura
    let src = "Table a {\n  id int [pk]\n}\nTable b {\n  id int [pk]\n  a_id int\n}\nTable x {\n  id int [pk]\n}\nTableGroup g {\n  x\n}\nRef: b.a_id > a.id\n";
    let schema = dbml_analysis::analyze(src);
    let pos = HashMap::from([
        ("a".to_owned(), coord(0.0, 0.0)),
        ("x".to_owned(), coord(500.0, 0.0)),
        ("b".to_owned(), coord(1000.0, 0.0)),
    ]);
    let edges = route_edges_collapsed(&schema, &pos, &collapsed(&["g"]));
    assert_eq!(edges.len(), 1);
    assert!(!crosses(
        &edges[0].points,
        500.0,
        0.0,
        GROUP_BLOCK_W,
        GROUP_BLOCK_H
    ));
    // a mesma rota, sem recolher, é a de sempre
    assert_eq!(
        serde_json::to_value(route_edges_collapsed(&schema, &pos, &HashSet::new())).unwrap(),
        serde_json::to_value(route_edges_internal(&schema, &pos)).unwrap()
    );
}

fn rect_of(
    schema: &schema::Schema,
    pos: &HashMap<String, NodeCoordinate>,
    name: &str,
) -> layout::Rect {
    let t = schema.table(name).unwrap();
    let p = pos[name];
    layout::Rect {
        x: p.x,
        y: p.y,
        w: CARD_W,
        h: card_h(t.columns.len()),
    }
}

#[test]
fn auto_layout_com_recolhido_leva_o_grupo_junto_e_evita_sobreposicao() {
    let schema = dbml_analysis::analyze(SRC);
    let current = positions();
    let flat = auto_layout_schema_collapsed(&schema, &collapsed(&["nucleo"]), Some(&current));
    // arranjo interno preservado: users e posts andam pelo mesmo delta
    let delta = |name: &str| {
        (
            flat[name].x - current[name].x,
            flat[name].y - current[name].y,
        )
    };
    let (du, dp) = (delta("users"), delta("posts"));
    assert!((du.0 - dp.0).abs() < 0.01 && (du.1 - dp.1).abs() < 0.01);
    // o bloco (tamanho fixo, na âncora das tabelas) não cai sobre as tabelas visíveis
    let anchor = (
        flat["users"].x.min(flat["posts"].x),
        flat["users"].y.min(flat["posts"].y),
    );
    let block = layout::Rect {
        x: anchor.0,
        y: anchor.1,
        w: GROUP_BLOCK_W,
        h: GROUP_BLOCK_H,
    };
    for name in ["logs", "audit"] {
        assert!(!block.intersects(&rect_of(&schema, &flat, name)), "{name}");
    }
    // sem posições atuais, o arranjo vem do auto-layout expandido
    let seed = auto_layout_schema_collapsed(&schema, &collapsed(&["nucleo"]), None);
    let expanded = auto_layout_schema(&schema);
    let rel = |p: &HashMap<String, NodeCoordinate>| {
        (p["posts"].x - p["users"].x, p["posts"].y - p["users"].y)
    };
    assert_eq!(rel(&seed), rel(&expanded));
    // sem recolhidos é o auto-layout de sempre
    assert_eq!(
        auto_layout_schema_collapsed(&schema, &HashSet::new(), Some(&current)),
        expanded
    );
}

#[test]
fn cena_sem_posicoes_usa_o_auto_layout_com_blocos() {
    let schema = dbml_analysis::analyze(SRC);
    let scene = compute_scene_collapsed(&schema, None, &collapsed(&["nucleo"]));
    let block = &scene.blocks[0];
    let block_rect = layout::Rect {
        x: block.x,
        y: block.y,
        w: block.w,
        h: block.h,
    };
    for name in ["logs", "audit"] {
        assert!(
            !block_rect.intersects(&rect_of(&schema, &scene.positions, name)),
            "{name}"
        );
    }
}

#[test]
fn sessao_guarda_o_recolhimento_entre_versoes_e_o_compare_ve_tudo() {
    let mut core = SessionCore::default();
    let pos = positions();
    core.set_collapsed_groups(collapsed(&["nucleo"]));
    let scene = core.update(SRC).scene(Some(&pos));
    assert_eq!(scene.blocks.len(), 1);
    // D9: a cena expandida ignora o recolhimento e é a de sempre
    let expanded = core.update(SRC).scene_expanded(Some(&pos));
    assert!(expanded.blocks.is_empty() && expanded.grouped_links.is_empty());
    assert_eq!(expanded.groups.len(), 1);
    assert_eq!(expanded.edges.len(), 4);
    // o estado da sessão não mudou
    assert_eq!(core.update(SRC).scene(Some(&pos)).blocks.len(), 1);
    // sobrevive a uma edição do texto, sem reanalisar o resto
    let edited = format!("{SRC}\n");
    assert_eq!(core.update(&edited).scene(Some(&pos)).blocks.len(), 1);
    // as rotas seguem o recolhimento
    let doc = core.document().unwrap();
    assert_eq!(doc.route_edges(&pos).len(), 1);
    assert_eq!(doc.route_grouped_links(&pos).len(), 1);
    assert!(doc.route_lineage_edges(&pos).is_empty());
    // expandir devolve tudo
    core.set_collapsed_groups(HashSet::new());
    let doc = core.document().unwrap();
    assert_eq!(doc.route_edges(&pos).len(), 4);
    assert!(doc.route_grouped_links(&pos).is_empty());
    assert!(doc.scene(Some(&pos)).blocks.is_empty());
}

#[test]
fn sessao_arrasta_o_bloco_e_refaz_o_auto_layout() {
    let mut core = SessionCore::default();
    let pos = positions();
    core.set_collapsed_groups(collapsed(&["nucleo"]));
    let doc = core.update(SRC);
    let moved = doc.translate_group(&pos, "nucleo", 200.0, -35.0);
    assert_eq!(moved["users"], coord(200.0, -35.0));
    assert_eq!(moved["posts"], coord(200.0, 265.0));
    assert_eq!(moved["logs"], pos["logs"], "só o grupo anda");
    assert_eq!(doc.translate_group(&pos, "nao_existe", 9.0, 9.0), pos);
    // o bloco acompanha o arrasto
    let scene = doc.scene(Some(&moved));
    assert_eq!((scene.blocks[0].x, scene.blocks[0].y), (200.0, -35.0));
    // auto-layout da sessão = o do núcleo com os grupos recolhidos
    let layout = doc.auto_layout(Some(&pos));
    let schema = dbml_analysis::analyze(SRC);
    assert_eq!(
        layout,
        auto_layout_schema_collapsed(&schema, &collapsed(&["nucleo"]), Some(&pos))
    );
}

#[test]
fn tabela_escondida_sem_posicao_gera_o_mesmo_bloco_na_cena_e_nas_rotas() {
    let mut core = SessionCore::default();
    core.set_collapsed_groups(collapsed(&["nucleo"]));
    let doc = core.update(SRC);
    // `posts` (escondida no bloco) fica sem posição; a cena e as rotas precisam completar igual
    let mut partial = positions();
    partial.remove("posts");
    // `users` longe do slot do auto-layout: muda a âncora do bloco só quando se usa `partial`
    partial.insert("users".into(), coord(5000.0, 4000.0));
    let scene = doc.scene(Some(&partial));
    let routed = doc.route_grouped_links(&partial);
    assert_eq!(
        serde_json::to_value(&scene.grouped_links).unwrap(),
        serde_json::to_value(&routed).unwrap(),
        "ligações agrupadas divergem entre cena e rotas"
    );
    // as arestas entre tabelas visíveis também usam as mesmas posições completadas
    assert_eq!(
        serde_json::to_value(&scene.edges).unwrap(),
        serde_json::to_value(doc.route_edges(&partial)).unwrap()
    );
}

#[test]
fn sessao_translate_group_nao_move_tabela_de_outro_bloco_recolhido() {
    let src = r"
Table t { id int [pk] }
Table u { id int [pk] }
Table v { id int [pk] }
TableGroup G1 {
  t
  u
}
TableGroup G2 {
  t
  v
}
";
    let mut core = SessionCore::default();
    core.set_collapsed_groups(collapsed(&["G1", "G2"]));
    let doc = core.update(src);
    let pos = HashMap::from([
        ("t".into(), coord(10.0, 20.0)),
        ("u".into(), coord(300.0, 80.0)),
        ("v".into(), coord(600.0, 90.0)),
    ]);
    let moved = doc.translate_group(&pos, "G2", 120.0, -40.0);
    assert_eq!(moved["t"], pos["t"], "t pertence ao bloco de G1");
    assert_eq!(moved["u"], pos["u"]);
    assert_eq!(moved["v"], coord(720.0, 50.0));
}
