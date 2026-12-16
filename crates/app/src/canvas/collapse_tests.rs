//! Grupos recolhidos no canvas do Desktop (#196): bloco, ligações agrupadas, seleção, arrasto,
//! navegação, modo Comparar, auto-layout, presença e menu de contexto.

use super::CtxOn;
use super::input::{CtxItem, context_menu_items};
#[cfg(target_os = "linux")]
use super::{Diagram, Drag};
use crate::actions::{CollapseAllGroups, DeleteSelection, ExpandAllGroups, ToggleGroupCollapse};
#[cfg(target_os = "linux")]
use gpui_kit::{AppContext as _, Entity, point, px};
#[cfg(target_os = "linux")]
use layout::{GROUP_BLOCK_H, GROUP_BLOCK_W, LinkKind, NodeId, Rect};
#[cfg(target_os = "linux")]
use std::collections::BTreeSet;

/// Três tabelas do grupo `billing` ligadas a `users`, fora dele, e uma relação interna `b → a`.
#[cfg(target_os = "linux")]
const SCHEMA: &str = "Table users {\n id int [pk]\n}\n\
Table a {\n id int [pk]\n user_id int [ref: > users.id]\n}\n\
Table b {\n id int [pk]\n user_id int [ref: > users.id]\n a_id int [ref: > a.id]\n}\n\
Table c {\n id int [pk]\n user_id int [ref: > users.id]\n}\n\
TableGroup billing {\n a\n b\n c\n}\n";

/// Posições de mundo das tabelas do cenário.
#[cfg(target_os = "linux")]
const POSITIONS: [(&str, f32, f32); 4] = [
    ("users", 0., 0.),
    ("a", 400., 0.),
    ("b", 400., 300.),
    ("c", 700., 0.),
];

/// Ponto dentro do bloco (canto superior esquerdo da caixa das tabelas do grupo).
#[cfg(target_os = "linux")]
const IN_BLOCK: (f32, f32) = (410., 10.);

#[cfg(target_os = "linux")]
fn scenario(cx: &mut gpui_kit::App, text: &str) -> Entity<Diagram> {
    let diagram = cx.new(|cx| Diagram::new(dbml_analysis::analyze(text), cx));
    diagram.update(cx, |d, _| d.merge_positions_for_test(&POSITIONS));
    diagram
}

#[cfg(target_os = "linux")]
fn run(test: impl FnOnce(&mut gpui_kit::App) + 'static) {
    gpui_kit::platform::headless().run(|cx| {
        gpui_kit::init(cx);
        test(cx);
        cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

/// Recolher troca as tabelas pelo bloco: some do acerto do mouse, da seleção e das rotas; as
/// relações para `users` viram uma ligação com contador e a interna some. Nada se move.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn collapsing_replaces_tables_with_a_block_and_groups_links() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, _| {
            let before = d.pos.clone();
            d.select_for_test(&["a", "b"]);
            assert!(d.toggle_selected_groups());
            let change = d.take_collapse_change().expect("mudança registrada");
            assert_eq!(change.before, BTreeSet::new());
            assert_eq!(change.selected.as_deref(), Some("a"));
            assert_eq!(change.multi, ["b".to_string()]);
            assert!(change.push_history);
            assert_eq!(d.take_collapse_change(), None, "o passo é lido uma vez só");
            assert_eq!(d.pos, before, "recolher não move tabela (D8)");

            // seleção: as tabelas escondidas dão lugar ao bloco
            assert_eq!(d.selection(), Vec::<String>::new());
            assert_eq!(d.selected_blocks(), ["billing".to_string()]);

            // acerto do mouse: o bloco no lugar das tabelas
            assert_eq!(d.table_at(IN_BLOCK), None);
            assert_eq!(d.column_at((410., 60.)), None);
            assert_eq!(d.block_at(IN_BLOCK).as_deref(), Some("billing"));
            assert_eq!(
                d.block_rect("billing"),
                Some(Rect {
                    x: 400.,
                    y: 0.,
                    w: GROUP_BLOCK_W,
                    h: GROUP_BLOCK_H,
                })
            );

            // relações escondidas não têm rota própria
            d.validate_routes();
            let routed = (0..d.schema.refs.len())
                .filter(|&i| d.ref_geom(i).is_some())
                .count();
            assert_eq!(routed, 0);

            // ligação agrupada: uma linha bloco ↔ users com contador 3; a interna some
            let links = d.block_links();
            assert_eq!(links.len(), 1, "{:?}", links.len());
            let link = &links[0];
            assert_eq!(link.kind, LinkKind::Relation);
            assert_eq!(link.count, 3);
            let ends = [link.from.clone(), link.to.clone()];
            assert!(ends.contains(&NodeId::GroupBlock("billing".into())));
            assert!(ends.contains(&NodeId::Table("users".into())));
            assert_ne!(link.segs.len(), 0);

            // ajustar à tela e minimapa: só users e o bloco
            let rects = d.content_rects(&d.pos.clone());
            assert_eq!(rects.len(), 2);
            assert!(rects.contains(&Rect {
                x: 400.,
                y: 0.,
                w: GROUP_BLOCK_W,
                h: GROUP_BLOCK_H,
            }));

            // expandir pelo bloco selecionado
            assert!(d.toggle_selected_groups());
            assert_eq!(
                d.take_collapse_change().map(|c| c.before),
                Some(BTreeSet::from(["billing".to_string()]))
            );
            assert_eq!(d.selected_blocks(), [] as [String; 0]);
            assert_eq!(d.pos, before);
            assert!(d.block_links().is_empty());
            assert_eq!(d.table_at((410., 10.)).map(|t| t.0).as_deref(), Some("a"));
        });
    });
}

/// Com uma única relação, a ligação do bloco mantém o desenho normal (cardinalidade, sem contador).
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn a_single_relation_to_the_block_keeps_the_normal_drawing() {
    run(|cx| {
        let diagram = scenario(
            cx,
            "Table users {\n id int [pk]\n}\nTable a {\n id int [pk]\n user_id int [ref: > users.id]\n}\nTableGroup g {\n a\n}\n",
        );
        diagram.update(cx, |d, _| {
            assert!(d.toggle_group("g"));
            let links = d.block_links();
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].count, 1);
            assert_eq!(links[0].ends, ("N", "1"));
        });
    });
}

/// Arrastar o bloco desloca todas as tabelas escondidas pelo mesmo vetor (D4); expandir mostra o
/// mesmo arranjo, 200 px à direita.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn dragging_the_block_moves_every_hidden_table() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, cx| {
            assert!(d.toggle_group("billing"));
            assert!(d.begin_drag(Drag::Group {
                name: "billing".into(),
                last: IN_BLOCK,
            }));
            assert!(d.drag_move((IN_BLOCK.0 + 200., IN_BLOCK.1), point(px(0.), px(0.))));
            d.end_drag(cx);
            assert!(d.toggle_group("billing"));
            assert_eq!(d.pos["a"], (600., 0.));
            assert_eq!(d.pos["b"], (600., 300.));
            assert_eq!(d.pos["c"], (900., 0.));
            assert_eq!(d.pos["users"], (0., 0.));
        });
    });
}

/// Ir até uma tabela escondida expande o grupo antes (um passo); tabela criada no grupo recolhido
/// também expande; tabela fora dele não.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn navigation_and_new_members_expand_the_group() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, _| {
            assert!(d.toggle_group("billing"));
            d.take_collapse_change();
            d.focus_table("b");
            assert!(d.collapsed_groups().is_empty());
            assert_eq!(
                d.take_collapse_change().map(|c| c.before),
                Some(BTreeSet::from(["billing".to_string()]))
            );
            assert_eq!(d.selection(), ["b".to_string()]);

            assert!(d.toggle_group("billing"));
            d.take_collapse_change();
            d.select("c");
            assert!(
                d.collapsed_groups().is_empty(),
                "selecionar pela lista também expande"
            );
            assert!(d.take_collapse_change().is_some());

            // tabela nova fora do grupo: continua recolhido
            assert!(d.toggle_group("billing"));
            d.take_collapse_change();
            d.set_schema(dbml_analysis::analyze(&format!(
                "{SCHEMA}Table solta {{\n id int\n}}\n"
            )));
            assert_eq!(d.collapsed_groups().len(), 1);
            assert_eq!(d.take_collapse_change(), None);

            // tabela nova dentro do grupo recolhido: expande
            d.set_schema(dbml_analysis::analyze(
                &SCHEMA
                    .replace(" c\n}", " c\n nova\n}")
                    .replace("TableGroup", "Table nova {\n id int\n}\nTableGroup"),
            ));
            assert!(d.collapsed_groups().is_empty());
            assert!(d.take_collapse_change().is_some());
        });
    });
}

/// "Selecionar tudo" e o retângulo de seleção nunca alcançam tabela escondida: pegam o bloco.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn select_all_and_marquee_take_the_block_never_hidden_tables() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, cx| {
            assert!(d.toggle_group("billing"));
            d.select_all_tables();
            assert_eq!(d.selection(), ["users".to_string()]);
            assert_eq!(d.selected_blocks(), ["billing".to_string()]);

            d.deselect();
            assert_eq!(d.selected_blocks(), [] as [String; 0]);
            assert!(d.begin_drag(Drag::Marquee {
                start: (-10., -10.),
                now: (2000., 2000.),
            }));
            d.end_drag(cx);
            assert_eq!(d.selection(), ["users".to_string()]);
            assert_eq!(d.selected_blocks(), ["billing".to_string()]);

            // defesa em profundidade: mesmo forçada, a seleção não devolve tabela escondida
            d.selected = Some("a".into());
            assert_eq!(d.selection(), Vec::<String>::new());
        });
    });
}

/// Soltar uma relação no bloco é recusado e a dica orienta a expandir o grupo.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn dropping_a_relation_on_a_block_is_refused_with_a_hint() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, _| {
            assert!(d.toggle_group("billing"));
            let from = ("users".to_string(), "id".to_string());
            assert_eq!(d.link_target(&from, IN_BLOCK), None);
            d.drag = Some(Drag::Link {
                from,
                now: IN_BLOCK,
            });
            assert!(d.hint().contains("billing"), "{}", d.hint());
        });
    });
}

/// Modo Comparar mostra tudo expandido, recusa recolher e não mexe no estado salvo (D9); o Viewer
/// da sala também não recolhe.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn compare_mode_and_viewer_do_not_touch_the_collapsed_state() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, cx| {
            assert!(d.toggle_group("billing"));
            d.take_collapse_change();
            let head = d.schema.clone();
            d.diff = Some(super::tests::diff_session(SCHEMA, &head));
            assert!(d.shown_collapsed().is_empty());
            assert_eq!(d.table_at(IN_BLOCK).map(|t| t.0).as_deref(), Some("a"));
            assert!(!d.toggle_group("billing"));
            assert!(!d.set_all_groups_collapsed(false));
            assert_eq!(d.collapsed_groups().len(), 1, "estado salvo intacto");
            d.diff = None;
            assert_eq!(d.block_at(IN_BLOCK).as_deref(), Some("billing"));

            d.set_collab_state(true, true, false, Vec::new(), cx);
            assert!(!d.set_all_groups_collapsed(false));
            assert_eq!(d.take_collapse_change(), None);
        });
    });
}

/// "Recolher todos" e "Expandir todos" são um passo cada.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn collapse_and_expand_all_are_one_step_each() {
    run(|cx| {
        let diagram = scenario(
            cx,
            &format!("{SCHEMA}Table x {{\n id int\n}}\nTableGroup outro {{\n x\n}}\n"),
        );
        diagram.update(cx, |d, _| {
            d.merge_positions_for_test(&[("x", 0., 600.)]);
            assert!(d.set_all_groups_collapsed(true));
            assert_eq!(d.collapsed_groups().len(), 2);
            assert_eq!(
                d.take_collapse_change().map(|c| c.before),
                Some(BTreeSet::new())
            );
            assert!(!d.set_all_groups_collapsed(true), "repetir não abre passo");
            assert!(d.set_all_groups_collapsed(false));
            assert_eq!(d.take_collapse_change().map(|c| c.before.len()), Some(2));
        });
    });
}

/// Auto-layout com o grupo recolhido: o bloco é um nó e as tabelas escondidas andam juntas,
/// preservando o arranjo interno (D7).
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn relayout_moves_hidden_tables_together() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, _| {
            assert!(d.toggle_group("billing"));
            let rel = |p: &std::collections::HashMap<String, (f32, f32)>| {
                let (ax, ay) = p["a"];
                [p["b"], p["c"]].map(|(x, y)| (x - ax, y - ay))
            };
            let inner = rel(&d.pos);
            d.relayout();
            assert_eq!(rel(d.positions()), inner);
        });
    });
}

/// Modo Foco: o bloco é vizinho se alguma tabela dele for; presença de quem seleciona uma tabela
/// escondida aparece no bloco.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn focus_and_presence_reach_the_block() {
    use crate::collab_bridge::RemotePeerView;
    use collab::{PeerAwareness, PeerInfo, PeerRole};
    run(|cx| {
        let diagram = scenario(
            cx,
            &format!("{SCHEMA}Table x {{\n id int\n}}\nTableGroup outro {{\n x\n}}\n"),
        );
        diagram.update(cx, |d, cx| {
            d.merge_positions_for_test(&[("x", 0., 600.)]);
            assert!(d.set_all_groups_collapsed(true));
            let seeds = std::collections::HashSet::from(["users".to_string()]);
            let sub = d.schema.neighborhood(&seeds, 1);
            assert!(d.block_in_focus(&sub, "billing"));
            assert!(!d.block_in_focus(&sub, "outro"));

            let info = PeerInfo {
                peer_id: "p1".into(),
                display_name: "Ana".into(),
                color: "#60a5fa".into(),
                role: PeerRole::Editor,
                capabilities: Vec::new(),
            };
            let awareness = PeerAwareness {
                peer_id: info.peer_id.clone(),
                display_name: info.display_name.clone(),
                color: info.color.clone(),
                role: info.role,
                seq: 1,
                cursor: None,
                selected_table: Some("b".into()),
                dragging_table: None,
                viewport: None,
            };
            let peers = vec![RemotePeerView {
                info,
                awareness: Some(awareness),
                direct_link: false,
            }];
            d.set_collab_state(true, false, false, peers, cx);
            assert_eq!(
                d.block_presence("billing"),
                [("Ana".to_string(), "#60a5fa".to_string())]
            );
            assert_eq!(d.block_presence("outro"), []);
        });
    });
}

/// Menu de contexto do bloco e do grupo: as ações de recolher, nunca "Excluir"; o fundo ganha
/// "recolher/expandir todos".
#[::core::prelude::v1::test]
fn block_and_group_context_menus_offer_collapse_actions_and_no_delete() {
    for on in [CtxOn::Block, CtxOn::Group] {
        let items = context_menu_items(on, 0);
        let actions: Vec<_> = items
            .iter()
            .filter_map(|item| match item {
                CtxItem::Action((_, _, action, danger)) => Some((action.boxed_clone(), *danger)),
                _ => None,
            })
            .collect();
        assert!(
            actions
                .iter()
                .any(|(a, _)| a.partial_eq(&ToggleGroupCollapse))
        );
        assert!(
            actions
                .iter()
                .any(|(a, _)| a.partial_eq(&CollapseAllGroups))
        );
        assert!(actions.iter().any(|(a, _)| a.partial_eq(&ExpandAllGroups)));
        assert!(
            actions
                .iter()
                .all(|(a, danger)| !danger && !a.partial_eq(&DeleteSelection))
        );
    }
    let background = context_menu_items(CtxOn::Background, 0);
    assert!(background.iter().any(|item| matches!(
        item,
        CtxItem::Action((_, _, action, _)) if action.partial_eq(&ExpandAllGroups)
    )));
}

/// `set_schema` sincroniza `selected_blocks`: se o grupo recolhido some do esquema, o bloco sai da
/// seleção; renomear o `TableGroup` no texto leva o recolhimento e a seleção junto (D12).
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn set_schema_syncs_selection_and_follows_group_rename() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, _| {
            d.select_for_test(&["a"]);
            assert!(d.toggle_selected_groups());
            d.take_collapse_change();
            assert_eq!(d.selected_blocks(), ["billing".to_string()]);

            // renomeia `TableGroup billing` -> `TableGroup cobranca` no texto
            d.set_schema(dbml_analysis::analyze(
                &SCHEMA.replace("TableGroup billing", "TableGroup cobranca"),
            ));
            assert_eq!(
                d.collapsed_groups(),
                BTreeSet::from(["cobranca".to_string()])
            );
            assert_eq!(d.selected_blocks(), ["cobranca".to_string()]);
            let rename_change = d.take_collapse_change().expect("sidecar/sala avisados");
            assert!(
                !rename_change.push_history,
                "texto já abriu o passo de undo"
            );
            assert!(d.is_hidden("a"));

            // remove o grupo do esquema: bloco sai da seleção
            let without_group = SCHEMA.split("TableGroup").next().unwrap();
            d.set_schema(dbml_analysis::analyze(without_group));
            assert_eq!(d.selected_blocks(), [] as [String; 0]);
            assert!(!d.is_hidden("a"));
        });
    });
}

/// `link_target` recusa o bloco recolhido mesmo quando outra tabela visível está por baixo dele.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn link_target_refuses_block_even_over_visible_table() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, _| {
            // coloca uma tabela visível exatamente sob o retângulo do bloco `billing`
            d.set_schema(dbml_analysis::analyze(&format!(
                "{SCHEMA}Table sobreposta {{\n id int [pk]\n}}\n"
            )));
            d.merge_positions_for_test(&[("sobreposta", 400., 0.)]);
            assert!(d.toggle_group("billing"));
            let from = ("users".to_string(), "id".to_string());
            assert_eq!(d.block_at(IN_BLOCK).as_deref(), Some("billing"));
            assert_eq!(
                d.link_target(&from, IN_BLOCK),
                None,
                "bloco está por cima e recusa a relação"
            );
        });
    });
}

/// Expansão automática ao ganhar membro em `set_schema` respeita modo Comparar e Viewer da sala.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn auto_expand_in_set_schema_respects_compare_mode_and_viewer() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, cx| {
            let grown_text = SCHEMA
                .replace(" c\n}", " c\n nova\n}")
                .replace("TableGroup", "Table nova {\n id int\n}\nTableGroup");
            assert!(d.toggle_group("billing"));
            d.take_collapse_change();

            // modo Comparar: não expande automaticamente
            let head = d.schema.clone();
            d.enter_diff(crate::git_base::BaseState::Ready(head), None);
            d.set_schema(dbml_analysis::analyze(&grown_text));
            assert_eq!(
                d.collapsed_groups(),
                BTreeSet::from(["billing".to_string()])
            );
            assert_eq!(d.take_collapse_change(), None);
            d.exit_diff();

            // Viewer na sala: também não expande automaticamente
            d.set_schema(dbml_analysis::analyze(SCHEMA));
            d.take_collapse_change();
            d.set_collab_state(true, true, false, Vec::new(), cx);
            d.set_schema(dbml_analysis::analyze(&grown_text));
            assert_eq!(
                d.collapsed_groups(),
                BTreeSet::from(["billing".to_string()])
            );
            assert_eq!(d.take_collapse_change(), None);
        });
    });
}

/// `enter_diff` limpa `selected_blocks` e `exit_diff` restaura os blocos ainda recolhidos.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn enter_diff_clears_selected_blocks_and_exit_restores() {
    run(|cx| {
        let diagram = scenario(cx, SCHEMA);
        diagram.update(cx, |d, _| {
            d.select_for_test(&["a"]);
            assert!(d.toggle_selected_groups());
            assert_eq!(d.selected_blocks(), ["billing".to_string()]);

            let head = d.schema.clone();
            d.enter_diff(crate::git_base::BaseState::Ready(head), None);
            assert_eq!(d.selected_blocks(), [] as [String; 0]);

            d.exit_diff();
            assert_eq!(d.selected_blocks(), ["billing".to_string()]);
        });
    });
}

/// Arrastar um bloco recolhido usa `translate_collapsed_group`: tabela compartilhada cujo dono é
/// outro grupo recolhido (anterior no esquema) não se move junto.
#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn dragging_block_does_not_move_table_owned_by_another_collapsed_block() {
    run(|cx| {
        let src = "Table shared {\n id int [pk]\n}\n\
Table only_b {\n id int [pk]\n}\n\
TableGroup first {\n shared\n}\n\
TableGroup second {\n shared\n only_b\n}\n";
        let diagram = cx.new(|cx| Diagram::new(dbml_analysis::analyze(src), cx));
        diagram.update(cx, |d, cx| {
            d.merge_positions_for_test(&[("shared", 0., 0.), ("only_b", 400., 0.)]);
            assert!(d.set_all_groups_collapsed(true));
            assert!(d.begin_drag(Drag::Group {
                name: "second".into(),
                last: (410., 10.),
            }));
            assert!(d.drag_move((610., 60.), point(px(0.), px(0.))));
            d.end_drag(cx);
            assert_eq!(
                d.pos["shared"],
                (0., 0.),
                "tabela pertence ao bloco `first`"
            );
            assert_eq!(d.pos["only_b"], (600., 50.));
        });
    });
}
