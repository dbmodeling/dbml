use super::CtxOn;
use super::diff_mode::{DiffSaved, DiffSession};
use super::input::context_menu_items;
use super::layout_routing::{ENUM_W, auto_layout, enum_h};
use super::overlays::tool_items;
#[cfg(target_os = "linux")]
use super::{DatabaseSource, Diagram};
use crate::actions::{
    ArrangeTables, DeleteSelection, GroupSelection, NewEnum, NewTable, Relayout, ToggleDiffMode,
    ToggleEditor, ToggleFocusMode, ToolHand, ToolSelect,
};
use crate::constants::ID_TOOL_DIFF;
use crate::git_base::BaseState;
#[cfg(target_os = "linux")]
use crate::glass::{Glass, Mode};
#[cfg(target_os = "linux")]
use crate::motion;
use gpui_kit::Action;
#[cfg(target_os = "linux")]
use gpui_kit::{App, AppContext as _, WindowOptions, point, px, size};
use layout::{CARD_W, HEADER_H, card_h};
use schema::Schema;
use std::collections::HashMap;
use std::rc::Rc;
#[cfg(target_os = "linux")]
use std::time::Instant;

#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
#[expect(
    clippy::too_many_lines,
    reason = "headless GPUI canvas motion scenario test"
)]
fn headless_motion_preserves_targets_and_direct_manipulation() {
    gpui_kit::platform::headless()
        .with_assets(crate::AppAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(motion::disabled());
            cx.text_system()
                .add_fonts(
                    crate::FONTS
                        .iter()
                        .map(|f| std::borrow::Cow::Borrowed(*f))
                        .collect(),
                )
                .unwrap();
            let (handle, diagram) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| {
                    let mut d = Diagram::new(
                        dbml_analysis::analyze("Table a {\n id int\n}\nTable b {\n id int\n}"),
                        cx,
                    );
                    d.glass = Some(Glass::of(Mode::Dark, false));
                    d
                })
            })
            .unwrap();
            let draw = |cx: &mut App| {
                cx.update_window(handle, |_, window, cx| {
                    window.draw(cx).clear(cx);
                })
                .unwrap();
            };
            draw(cx);
            draw(cx);
            let mut restore = None;
            diagram.update(cx, |d, cx| {
                assert!(!d.needs_fit);
                assert!(d.viewport_motion.is_none());
                d.selected = Some("a".into());
                let before_resize = d.pan;
                let old_size = d.size;
                d.resize_viewport(d.origin, size(old_size.width - px(100.), old_size.height - px(40.)));
                assert_eq!(d.pan, (before_resize.0 - 50., before_resize.1 - 20.));
                d.resize_viewport(d.origin, old_size);
                assert_eq!(d.pan, before_resize);
                let before = (d.pan, d.zoom);
                d.zoom_by(1.25);
                d.zoom_by(1.25);
                assert!((d.viewport().0 - before.1 * 1.25 * 1.25).abs() < 0.0001);
                if !motion::disabled() {
                    assert!(d.viewport_motion.is_some());
                }
                let target = d.viewport();
                d.advance_motion(Instant::now() + motion::SLOW, false);
                assert_eq!((d.zoom, d.pan.0, d.pan.1), target);
                d.fit();
                d.zoom_at((200., 100.), 1.1);
                assert!(d.viewport_motion.is_none());
                d.pos.get_mut("a").unwrap().0 += 300.;
                d.relayout();
                assert_eq!(*d.positions(), auto_layout(&d.schema));
                d.interrupt_motion();
                assert!(d.layout_motion.is_none());
                assert_eq!(d.positions(), &d.pos);
                let added = dbml_analysis::analyze(
                    "Table a {\n id int\n}\nTable b {\n id int\n}\nTable c {\n id int\n}",
                );
                d.set_schema(added.clone());
                d.apply_snapshot(added, d.pos.clone(), Some("c".into()), None, Vec::new());
                assert_eq!(d.appearing.contains_key("c"), !motion::disabled());
                // posições do sidecar: respeita as salvas, completa as ausentes, ignora as órfãs
                d.seed_positions(HashMap::from([("a".to_string(), (500., 600.)), ("ghost".to_string(), (1., 1.))]));
                assert_eq!(d.pos["a"], (500., 600.));
                assert!(!d.pos.contains_key("ghost"));
                assert!(d.pos.contains_key("b") && d.pos.contains_key("c"));
                // tabela ausente de `pos` nunca entra em pânico (#94)
                let saved_a = d.pos.remove("a");
                d.fit();
                let _ = d.column_at((0., 0.));
                let _ = d.table_at((0., 0.));
                if let Some(p) = saved_a {
                    d.pos.insert("a".to_string(), p);
                }
                // cache de rotas: reaproveita sem mudança (pan/zoom não contam), recalcula ao mover
                d.set_schema(dbml_analysis::analyze(
                    "Table a {\n id int\n}\nTable b {\n id int\n}\nTable c {\n id int\n}\nRef: a.id > b.id",
                ));
                d.validate_routes();
                let first = d.ref_geom(0).unwrap();
                d.pan.0 += 50.;
                d.zoom *= 1.1;
                d.validate_routes();
                assert!(Rc::ptr_eq(&first, &d.ref_geom(0).unwrap()));
                assert_eq!(d.ref_at((-1e6, -1e6)), None);
                d.pos.get_mut("c").unwrap().0 += 10.;
                d.validate_routes();
                assert!(!Rc::ptr_eq(&first, &d.ref_geom(0).unwrap()));
                // modo Comparar: base lida em segundo plano; só o último pedido é aceito
                let stale = d.begin_diff();
                let ticket = d.begin_diff();
                assert!(d.diff_waiting_for(ticket) && !d.diff_waiting_for(stale));
                assert!(!d.finish_diff(stale, Ok(Schema::default())));
                let base = dbml_analysis::analyze(
                    "Table a {\n id int\n}\nTable b {\n id int\n}\nTable c {\n id int\n}\nTable old {\n id int\n}",
                );
                assert!(d.finish_diff(ticket, Ok(base)));
                assert!(!d.diff_waiting_for(ticket));
                // o cartão fantasma (abaixo do diagrama) cabe no "ajustar à tela"
                let ghost = d.diff.as_ref().unwrap().ghost_rects()[0];
                d.do_fit();
                let (vw, vh) = (f32::from(d.size.width), f32::from(d.size.height));
                let (gx0, gy0) = (ghost.x * d.zoom + d.pan.0, ghost.y * d.zoom + d.pan.1);
                let (gx1, gy1) = (gx0 + ghost.w * d.zoom, gy0 + ghost.h * d.zoom);
                assert!(gx0 >= 0. && gy0 >= 0. && gx1 <= vw && gy1 <= vh, "{ghost:?}");
                assert!(d.minimap_has_cards());
                d.exit_diff();
                assert!(!d.finish_diff(ticket, Ok(Schema::default())));
                assert!(!d.diff_active());
                // comparar com banco: a base já vem lida, e a migração leva o banco ao modelo
                restore = Some(d.schema.clone());
                d.set_schema(dbml_analysis::analyze(
                    "Table a {\n id int\n full_name varchar\n}",
                ));
                let pending = d.begin_diff();
                d.start_database_diff(
                    dbml_analysis::analyze(
                        "Table a {\n id int\n name varchar\n}\nTable old {\n id int\n}",
                    ),
                    DatabaseSource {
                        label: "postgres://h/db".into(),
                        dialect: dbml_analysis::SqlDialect::Postgres,
                        schemas: Vec::new(),
                    },
                );
                assert!(!d.finish_diff(pending, Ok(Schema::default())));
                let view = d.diff.as_ref().unwrap().view.clone();
                let item = view.items.iter().position(|i| i.label == "a.name").unwrap();
                let one = d.changes_to_bring(Some(item)).unwrap();
                assert_eq!((one.summary().added, one.summary().removed), (1, 0));
                let all = d.changes_to_bring(None).unwrap();
                assert_eq!((all.summary().added, all.summary().removed), (2, 1));
                d.open_migration();
                let (up, file) = d.migration_script().unwrap();
                assert!(up.contains("DROP COLUMN") && file.ends_with("postgres.up.sql"), "{up}");
                d.toggle_rename(&"a.name=a.full_name".parse().unwrap());
                let (up, _) = d.migration_script().unwrap();
                assert!(up.contains("RENAME COLUMN") && !up.contains("DROP COLUMN"), "{up}");
                // a renomeação deixa de valer quando o modelo muda
                d.set_schema(dbml_analysis::analyze("Table a {\n id int\n}"));
                let (up, _) = d.migration_script().unwrap();
                assert!(!up.contains("RENAME"), "{up}");
                // com erros no texto o esquema está incompleto: nada de DROP por engano
                d.set_has_errors(true);
                assert!(d.migration_script().is_none());
                d.set_has_errors(false);
                assert!(d.migration_script().is_some());
                assert!(d.close_migration() && !d.close_migration());
                cx.notify();
            });
            // desenha o resumo e o preview (com aviso, renomeação sugerida e script)
            draw(cx);
            diagram.update(cx, |d, cx| {
                d.set_schema(dbml_analysis::analyze(
                    "Table a {\n id int\n full_name varchar\n}",
                ));
                d.open_migration();
                cx.notify();
            });
            draw(cx);
            diagram.update(cx, |d, cx| {
                d.exit_diff();
                d.set_schema(restore.take().unwrap());
                cx.notify();
            });
            draw(cx);
            cx.update_window(handle, |_, window, cx| {
                diagram.update(cx, |d, cx| {
                    d.open_context_menu(point(px(50.), px(50.)), window, cx);
                });
            })
            .unwrap();
            draw(cx);
            cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
        });
}

/// Viewer da sala ao vivo: nenhum arrasto mutante (cartões, ligação, grupo, enum, alça) começa
/// nem altera posições; pan, seleção por retângulo e zoom continuam funcionando.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn viewer_cannot_move_or_link_but_can_pan_and_zoom() {
    use super::Drag;
    gpui_kit::platform::headless()
        .with_assets(crate::AppAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(motion::disabled());
            let diagram = cx.new(|cx| {
                Diagram::new(
                    dbml_analysis::analyze("Table a {\n id int\n}\nTable b {\n id int\n}"),
                    cx,
                )
            });
            diagram.update(cx, |d, cx| {
                let origin = point(px(0.), px(0.));
                d.pos.insert("a".into(), (0., 0.));
                d.selected = Some("a".into());

                // sem sala (ou Editor): arrastar o cartão move a tabela
                assert!(!d.layout_locked());
                assert!(d.begin_drag(Drag::Cards { last: (0., 0.) }));
                assert!(d.drag_move((10., 5.), origin));
                assert_eq!(d.pos["a"], (10., 5.));
                d.drag = None;

                // Viewer: nenhum arrasto que muta o diagrama começa
                d.set_collab_state(true, true, false, Vec::new(), cx);
                assert!(d.layout_locked());
                let before = d.pos.clone();
                let edges = d.edges.clone();
                for drag in [
                    Drag::Cards { last: (0., 0.) },
                    Drag::Link {
                        from: ("a".into(), "id".into()),
                        now: (0., 0.),
                    },
                    Drag::Group {
                        name: "g".into(),
                        last: (0., 0.),
                    },
                    Drag::Enum {
                        name: "e".into(),
                        last: (0., 0.),
                    },
                    Drag::Edge {
                        last: (0., 0.),
                        start: edges.clone(),
                    },
                ] {
                    assert!(!d.begin_drag(drag));
                    assert!(d.drag.is_none());
                }

                // defesa em profundidade: arrasto mutante forçado não move e é descartado
                d.drag = Some(Drag::Cards { last: (0., 0.) });
                assert!(!d.drag_move((50., 50.), origin));
                assert_eq!(d.pos, before);
                assert!(d.drag.is_none());

                // ... e se algo moveu, soltar devolve as posições de antes do arrasto
                d.drag_start_pos = Some(before.clone());
                d.drag = Some(Drag::Cards { last: (0., 0.) });
                d.pos.get_mut("a").unwrap().0 += 99.;
                d.end_drag(cx);
                assert_eq!(d.pos, before);
                assert_eq!(d.edges, edges);
                assert!(d.drag.is_none());

                // pan continua livre
                let pan0 = d.pan;
                assert!(d.begin_drag(Drag::Pan { last: origin }));
                assert!(d.drag_move((0., 0.), point(px(30.), px(-12.))));
                assert_eq!(d.pan, (pan0.0 + 30., pan0.1 - 12.));
                d.drag = None;

                // seleção por retângulo continua livre
                assert!(d.begin_drag(Drag::Marquee {
                    start: (0., 0.),
                    now: (0., 0.),
                }));
                d.drag = None;

                // zoom continua livre
                let z0 = d.viewport().0;
                d.zoom_by(1.25);
                assert!((d.viewport().0 - z0 * 1.25).abs() < 0.0001);
                assert_eq!(d.pos, before);

                // sair da sala devolve a edição
                d.set_collab_state(false, false, false, Vec::new(), cx);
                assert!(!d.layout_locked());
                assert!(d.begin_drag(Drag::Cards { last: (0., 0.) }));
            });
            cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
        });
}

#[::core::prelude::v1::test]
fn sample_layout_respects_groups_and_does_not_overlap() {
    let s = dbml_analysis::analyze(include_str!("../../assets/sample.dbml"));
    let p = auto_layout(&s);
    let x = |n: &str| p[n].0;
    // dentro de cada grupo, quem referencia fica à direita
    assert!(x("orders") < x("order_items"), "{p:?}");
    assert!(x("products") < x("reviews"), "{p:?}");
    // nenhum par de cartões se sobrepõe
    for a in &s.tables {
        for b in &s.tables {
            if a.name >= b.name {
                continue;
            }
            let (pa, pb) = (p[&a.name], p[&b.name]);
            let (ha, hb) = (card_h(a.columns.len()), card_h(b.columns.len()));
            let apart = pa.0 + CARD_W <= pb.0
                || pb.0 + CARD_W <= pa.0
                || pa.1 + ha <= pb.1
                || pb.1 + hb <= pa.1;
            assert!(apart, "{} e {} se sobrepõem: {p:?}", a.name, b.name);
        }
    }
}
/// Importação de SQL com enums: nenhum cartão (tabela ou enum) pode ficar sobre outro, e
/// enum com schema precisa receber posição sob a chave qualificada usada na renderização.
#[::core::prelude::v1::test]
fn imported_schema_with_enums_has_no_overlapping_cards() {
    use std::fmt::Write as _;
    let mut dbml = String::new();
    for i in 0..24 {
        let _ = write!(dbml, "Table t{i} {{\n  id int [pk]\n");
        for c in 0..(i * 7 % 23) {
            let _ = writeln!(dbml, "  c{c} int");
        }
        if i > 0 {
            let _ = writeln!(dbml, "  parent int [ref: > t{}.id]", i / 3);
        }
        dbml.push_str("}\n");
    }
    for i in 0..6 {
        let _ = write!(
            dbml,
            "Enum app.kind{i} {{\n  a\n  b\n  c\n  d\n  e\n  f\n  g\n  h\n}}\n"
        );
    }
    let s = dbml_analysis::analyze(&dbml);
    assert_eq!((s.tables.len(), s.enums.len()), (24, 6));
    let p = auto_layout(&s);
    let mut rects: Vec<layout::Rect> = Vec::new();
    for t in &s.tables {
        let (x, y) = p[&t.qualified_name()];
        rects.push(layout::Rect {
            x,
            y,
            w: CARD_W,
            h: card_h(t.columns.len()),
        });
    }
    for e in &s.enums {
        let (x, y) = p[&format!("enum:app.{}", e.name)];
        rects.push(layout::Rect {
            x,
            y,
            w: ENUM_W,
            h: enum_h(e),
        });
    }
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(!a.intersects(b), "{a:?} sobrepõe {b:?}");
        }
    }
}

/// Ações e divisores da ilha de ferramentas.
#[::core::prelude::v1::test]
fn tool_island_order_and_separators() {
    let want: [(&str, &dyn Action, bool); 10] = [
        ("tool-select", &ToolSelect, false),
        ("tool-hand", &ToolHand, false),
        ("tool-table", &NewTable, true),
        ("tool-enum", &NewEnum, false),
        ("tool-group", &GroupSelection, false),
        ("tool-layout", &Relayout, true),
        ("tool-focus", &ToggleFocusMode, false),
        (ID_TOOL_DIFF, &ToggleDiffMode, false),
        ("tool-editor", &ToggleEditor, false),
        (
            crate::constants::ID_TOOL_COLLAB,
            &crate::actions::ToggleCollabPopover,
            true,
        ),
    ];
    let got = tool_items();
    assert_eq!(got.len(), want.len());
    for ((id, _, _, a, sep), (wid, wa, wsep)) in got.iter().zip(want) {
        assert_eq!((*id, *sep), (wid, wsep));
        assert!(a.partial_eq(wa), "{id}: ação errada");
    }
}

pub(super) fn diff_session(base: &str, head: &Schema) -> DiffSession {
    let base = dbml_analysis::analyze(base);
    let view = crate::diff_view::build_diff_view(&schema::diff_schemas(&base, head));
    DiffSession {
        database: None,
        migration: None,
        base: BaseState::Ready(base),
        view: Rc::new(view),
        ghost_tables: HashMap::from([("old".to_string(), (0., 900.))]),
        ghost_enums: HashMap::from([("gone".to_string(), (400., 900.))]),
        cursor: None,
        saved: DiffSaved {
            pan: (0., 0.),
            zoom: 1.,
            selected: None,
            selected_enum: None,
            multi: Vec::new(),
            selected_blocks: Vec::new(),
            selected_ref: None,
            focus_mode: false,
            highlighted_column: None,
        },
    }
}

/// Cartões fantasma (removidos) entram nos limites do "ajustar à tela" e do minimapa.
#[::core::prelude::v1::test]
fn ghost_cards_extend_the_diagram_bounds() {
    let head = dbml_analysis::analyze("Table a {\n id int\n}\n");
    let s = diff_session(
        "Table a {\n id int\n}\nTable old {\n id int\n x int\n}\nEnum gone {\n  v\n}\n",
        &head,
    );
    let ghosts = s.ghost_rects();
    let old_h = card_h(2);
    assert_eq!(ghosts.len(), 2);
    assert!(ghosts.contains(&layout::Rect {
        x: 0.,
        y: 900.,
        w: CARD_W,
        h: old_h
    }));
    let gone = &dbml_analysis::analyze("Enum gone {\n  v\n}\n").enums[0];
    assert!(ghosts.contains(&layout::Rect {
        x: 400.,
        y: 900.,
        w: ENUM_W,
        h: enum_h(gone)
    }));
    let head_card = layout::Rect {
        x: 0.,
        y: 0.,
        w: CARD_W,
        h: card_h(1),
    };
    let b = crate::canvas_geom::world_bounds(std::iter::once(head_card).chain(ghosts));
    assert_eq!(
        b,
        Some((0., 0., 400. + ENUM_W, 900. + old_h.max(enum_h(gone))))
    );
    // base ainda carregando: nenhum fantasma
    let mut loading = diff_session("Table old {}\n", &head);
    loading.base = BaseState::Loading(1);
    loading.view = Rc::default();
    assert_eq!(loading.ghost_rects(), Vec::new());
}

/// Enum v4: cabeçalho + linhas de 26px + 6px de respiro em cima e embaixo.
#[::core::prelude::v1::test]
fn enum_card_height_matches_v4_rows() {
    let s = dbml_analysis::analyze("Enum e {\n  a\n  b\n}\n");
    assert_eq!(enum_h(&s.enums[0]), HEADER_H + 2. * 26. + 12.);
    assert_eq!(ENUM_W, 220.);
}

/// Menu de contexto: itens e ações por alvo, na ordem exibida.
#[::core::prelude::v1::test]
fn context_menu_items_per_target() {
    use super::input::{CtxAction, CtxItem};
    let names = |on: CtxOn, selected: usize| -> Vec<&str> {
        context_menu_items(on, selected)
            .iter()
            .map(|item| match item {
                CtxItem::Separator => "-",
                CtxItem::Action((label, ..)) | CtxItem::Submenu(label, _) => *label,
            })
            .collect()
    };
    let submenu = |selected: usize| -> Vec<CtxAction> {
        context_menu_items(CtxOn::Table, selected)
            .into_iter()
            .find_map(|item| match item {
                CtxItem::Submenu(_, actions) => Some(actions),
                _ => None,
            })
            .unwrap_or_default()
    };
    assert_eq!(
        names(CtxOn::Table, 1),
        [
            "Renomear",
            "Copiar",
            "Recortar",
            "Duplicar",
            "Ver no DBML",
            "Alternar detalhe do cartão",
            "Agrupar tabelas selecionadas",
            "Desagrupar",
            "-",
            "Excluir tabela",
        ]
    );
    assert!(names(CtxOn::Table, 2).contains(&"Excluir tabelas selecionadas"));
    assert_eq!(
        names(CtxOn::Background, 0),
        [
            "Nova tabela",
            "Novo enum",
            "Colar",
            "Selecionar tudo",
            "Auto-layout",
            "Ajustar à tela",
            "Alternar editor DBML",
            "-",
            "Grupos: recolher todos",
            "Grupos: expandir todos",
        ]
    );
    assert_eq!(
        names(CtxOn::Edge, 0),
        ["Relação: reta/curva", "Relação: restaurar curva automática"]
    );
    // alinhar a partir de 2 tabelas; distribuir só com 3
    assert_eq!(submenu(1).len(), 0);
    assert_eq!(submenu(2).len(), 6);
    assert_eq!(submenu(3).len(), 8);
    assert!(
        submenu(3)[6]
            .2
            .partial_eq(&ArrangeTables(layout::Arrange::DistributeX))
    );
    let destructive: Vec<bool> = context_menu_items(CtxOn::Table, 1)
        .iter()
        .filter_map(|item| match item {
            CtxItem::Action((_, _, action, true)) => Some(action.partial_eq(&DeleteSelection)),
            _ => None,
        })
        .collect();
    assert_eq!(destructive, [true]);
}

/// Nível de detalhe: altura, acerto do mouse, âncora das relações, seleção por retângulo,
/// renomear e modo Comparar.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn detail_level_changes_every_visible_measure() {
    use schema::{DetailConfig, DetailLevel, DetailLevels};
    gpui_kit::platform::headless().run(|cx| {
        gpui_kit::init(cx);
        let diagram = cx.new(|cx| {
            Diagram::new(
                dbml_analysis::analyze(
                    "Table a {\n id int [pk]\n title text\n b_id int [ref: > b.id]\n}\nTable b {\n id int [pk]\n note text\n}",
                ),
                cx,
            )
        });
        diagram.update(cx, |d, cx| {
            d.pos.insert("a".into(), (0., 0.));
            d.pos.insert("b".into(), (800., 0.));
            let height = |d: &Diagram, name: &str| {
                d.table_rects().into_iter().find(|(n, _)| n == name).unwrap().1.h
            };
            let anchor = |d: &Diagram| {
                d.validate_routes();
                d.ref_geom(0).unwrap().4[0].y
            };
            assert_eq!(height(d, "a"), card_h(3));
            let last_row = (10., HEADER_H + 4. + 2.5 * layout::ROW_H);
            assert_eq!(d.column_at(last_row).unwrap().1, "b_id");
            assert_eq!(anchor(d), last_row.1);

            // só chaves: `title` some e `b_id` sobe uma linha
            assert!(!d.cycle_detail(false), "sem seleção não muda nada");
            d.select("a");
            assert!(d.cycle_detail(false));
            assert_eq!(height(d, "a"), card_h(2));
            let second_row = (10., HEADER_H + 4. + 1.5 * layout::ROW_H);
            assert_eq!(d.column_at(second_row).unwrap().1, "b_id");
            assert_eq!(d.column_at(last_row), None);
            assert_eq!(d.table_at(last_row), None);
            assert_eq!(anchor(d), second_row.1);

            // só cabeçalho: a relação sai do cabeçalho e o ajuste à tela usa a altura visível
            assert!(d.cycle_detail(false));
            assert_eq!(height(d, "a"), card_h(0));
            assert_eq!(anchor(d), HEADER_H / 2.);
            assert_eq!(d.content_rects(&d.pos)[0].h, card_h(0));
            assert_eq!(d.table_at((10., 10.)).as_deref(), Some("a"), "o cabeçalho segue sendo alvo");
            assert_eq!(d.selected().unwrap().columns.len(), 3, "o inspector vê tudo");
            // o retângulo de seleção ignora a área que o cartão deixou de ocupar
            d.deselect();
            d.drag = Some(super::Drag::Marquee { start: (0., card_h(0) + 5.), now: (50., 400.) });
            d.end_drag(cx);
            assert_eq!(d.selection(), Vec::<String>::new());

            // renomear leva o nível junto; o modo Comparar mostra tudo
            let at = d.pos.get("a").copied();
            d.set_schema(dbml_analysis::analyze("Table z {\n id int [pk]\n x int\n}"));
            d.rename("a", "z", at);
            assert_eq!(
                d.detail(),
                &DetailConfig {
                    default: DetailLevel::Full,
                    tables: DetailLevels::from([("z".into(), DetailLevel::Header)]),
                }
            );
            assert_eq!(d.pos["z"], (0., 0.));
            let ticket = d.begin_diff();
            assert!(d.finish_diff(ticket, Ok(Schema::default())));
            assert_eq!(height(d, "z"), card_h(2));
            assert!(!d.cycle_detail(true));
            d.exit_diff();
            assert_eq!(height(d, "z"), card_h(0));

            // alternar padrão do diagrama: Full -> Keys -> Header (absorve override `z`) -> Full
            assert!(d.cycle_detail(true));
            assert_eq!(d.detail().default, DetailLevel::Keys);
            assert_eq!(d.detail().effective("z"), DetailLevel::Header);
            assert!(d.cycle_detail(true));
            assert_eq!(d.detail().default, DetailLevel::Header);
            assert!(d.detail().tables.is_empty());
            assert!(d.cycle_detail(true));
            assert!(d.detail().is_empty() && d.detail_view.is_none());
        });
        cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

/// Estado de grupos recolhidos da sessão: ignora grupo inexistente ou vazio, leva o estado na
/// renomeação e nunca mexe no esquema nem nas posições.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn collapsed_groups_state_ignores_unknown_and_follows_rename() {
    use std::collections::BTreeSet;
    gpui_kit::platform::headless().run(|cx| {
        gpui_kit::init(cx);
        let diagram = cx.new(|cx| {
            Diagram::new(
                dbml_analysis::analyze(
                    "Table a {\n id int\n}\nTable b {\n id int\n}\nTableGroup core {\n a\n b\n}\nTableGroup vazio {\n}",
                ),
                cx,
            )
        });
        diagram.update(cx, |d, _| {
            d.pos.insert("a".into(), (10., 20.));
            let names = |d: &Diagram| d.collapsed_groups().into_iter().collect::<Vec<_>>();
            assert_eq!(names(d), Vec::<String>::new());

            assert!(d.set_group_collapsed("core", true));
            assert!(!d.set_group_collapsed("core", true), "repetir não muda nada");
            assert!(!d.set_group_collapsed("fantasma", true), "grupo inexistente é ignorado");
            assert!(!d.set_group_collapsed("vazio", true), "grupo vazio não gera bloco");
            assert_eq!(names(d), vec!["core".to_string()]);
            assert_eq!(d.pos["a"], (10., 20.), "recolher não move tabela");

            // a lista persistível preserva nomes ainda ausentes do esquema (edição de texto em curso)
            d.set_collapsed_groups(BTreeSet::from(["core".into(), "depois".into()]));
            assert_eq!(names(d), vec!["core".to_string()]);
            assert_eq!(d.collapsed_group_names().len(), 2);

            // renomear no texto já leva o estado junto automaticamente (D12)
            d.set_schema(dbml_analysis::analyze(
                "Table a {\n id int\n}\nTable b {\n id int\n}\nTableGroup novo {\n a\n b\n}",
            ));
            assert_eq!(names(d), vec!["novo".to_string()]);
            assert!(!d.rename_group("core", "outro"), "origem já foi renomeada");
            assert!(d.rename_group("novo", "outro"));
            assert!(d.collapsed_group_names().contains("outro"));
            assert!(d.rename_group("outro", "novo"));

            assert!(d.set_group_collapsed("novo", false));
            assert!(!d.collapsed_group_names().contains("novo"));
        });
        cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn smart_guides_and_grid_snap_with_alt_bypass_during_drag() {
    gpui_kit::platform::headless().run(|cx| {
        gpui_kit::init(cx);
        let diagram = cx.new(|cx| {
            Diagram::new(
                dbml_analysis::analyze("Table a { id int [pk] }\nTable b { id int [pk] }"),
                cx,
            )
        });
        diagram.update(cx, |d, cx| {
            d.pos.insert("a".into(), (0., 0.));
            d.pos.insert("b".into(), (100., 200.));
            d.select("a");
            d.drag_start_pos = Some(d.pos.clone());
            assert!(d.begin_drag(super::Drag::Cards { last: (0., 0.) }));

            // Drag near b.x=100 (within 6px threshold): snaps X to 100 and emits vertical guide
            assert!(d.drag_move_with_alt((103., 40.), point(px(0.), px(0.)), false));
            assert_eq!(d.pos["a"], (100., 40.));
            assert_ne!(d.snap_guides(), []);

            // Alt bypasses snapping and clears guides
            assert!(d.drag_move_with_alt((103., 40.), point(px(0.), px(0.)), true));
            assert_eq!(d.pos["a"], (103., 40.));
            assert_eq!(d.snap_guides(), []);

            // Grid snap snaps to 16px increments when outside smart-guide threshold
            assert!(d.toggle_grid_snap());
            assert!(d.drag_move_with_alt((23., 39.), point(px(0.), px(0.)), false));
            assert_eq!(d.pos["a"], (16., 32.));

            d.end_drag(cx);
            assert_eq!(d.snap_guides(), []);
        });
        cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
