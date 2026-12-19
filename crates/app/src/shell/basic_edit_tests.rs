//! Edição básica no canvas com o shell inteiro montado (headless): teclas reais, texto, posições,
//! desfazer e sidecar.

#![cfg(target_os = "linux")]

use super::*;
use crate::constants::{NUDGE_FINE_STEP, NUDGE_STEP};
use schema::DetailLevel;

const SRC: &str = "Table a {\n  id int [pk]\n  title text\n}\n\nTable b {\n  id int [pk]\n  a_id int [ref: > a.id]\n}\n\nTable c {\n  id int [pk]\n}\n";

struct Fixture {
    win: AnyWindowHandle,
    shell: Entity<Shell>,
    dbml: PathBuf,
}

impl Fixture {
    fn new(dir: &Path, cx: &mut App) -> Self {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        cx.bind_keys(actions::catalog().into_iter().filter_map(|e| e.binding));
        cx.bind_keys(actions::tools_grip_bindings());
        // sem rede nem tour: o updater fica desligado na configuração isolada dos testes
        let prefs = crate::settings::Settings {
            auto_update: false,
            onboarding_done: true,
            sample_shown: true,
            ..Default::default()
        };
        crate::settings::save(&prefs);
        let (win, shell) = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| Shell::new(None, Mode::Dark, false, window, cx))
        })
        .unwrap();
        register_global_actions(win, &shell, cx);
        let dbml = dir.join("schema.dbml");
        std::fs::write(&dbml, SRC).unwrap();
        let fixture = Self { win, shell, dbml };
        let path = fixture.dbml.clone();
        fixture.update(cx, |shell, window, cx| {
            shell.add_doc(SRC.into(), Some(path), "schema.dbml".into(), window, cx);
            shell.with_diagram(cx, |d| {
                d.merge_positions_for_test(&[("a", 0., 0.), ("b", 500., 40.), ("c", 1200., 90.)]);
            });
        });
        fixture.draw(cx);
        fixture
    }

    fn update<R>(
        &self,
        cx: &mut App,
        f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        self.win
            .update(cx, |_, window, cx| {
                self.shell.update(cx, |shell, cx| f(shell, window, cx))
            })
            .unwrap()
    }

    fn draw(&self, cx: &mut App) {
        self.win
            .update(cx, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
    }

    fn keys(&self, cx: &mut App, keys: &str) {
        for key in keys.split(' ') {
            self.win
                .update(cx, |_, window, cx| {
                    window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                })
                .unwrap();
            self.draw(cx);
        }
    }

    fn focus_canvas(&self, cx: &mut App) {
        self.update(cx, |shell, window, cx| {
            let handle = shell.doc().unwrap().diagram.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        });
        self.draw(cx);
    }

    fn select(&self, cx: &mut App, names: &[&str]) {
        self.update(cx, |shell, _, cx| {
            shell.with_diagram(cx, |d| d.select_for_test(names));
        });
        self.draw(cx);
    }

    fn text(&self, cx: &App) -> String {
        let shell = self.shell.read(cx);
        shell.doc().unwrap().editor.read(cx).value().to_string()
    }

    fn selection(&self, cx: &App) -> Vec<String> {
        self.shell
            .read(cx)
            .doc()
            .unwrap()
            .diagram
            .read(cx)
            .selection()
    }

    fn pos(&self, cx: &App, name: &str) -> (f32, f32) {
        let shell = self.shell.read(cx);
        shell.doc().unwrap().diagram.read(cx).positions()[name]
    }

    fn table_count(&self, cx: &App) -> usize {
        dbml_analysis::analyze(&self.text(cx)).tables.len()
    }
}

fn run(test: impl FnOnce(&Fixture, &mut App) + 'static) {
    gpui_kit::platform::headless()
        .with_assets(crate::AppAssets)
        .run(move |cx| {
            let dir = tempfile::tempdir().unwrap();
            let fixture = Fixture::new(dir.path(), cx);
            test(&fixture, cx);
            if let Some(config) = crate::session::config_dir() {
                let _ = std::fs::remove_dir_all(config);
            }
            cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
        });
}

/// Um teste só: a configuração isolada é do processo, e a plataforma headless é por thread.
#[::core::prelude::v1::test]
fn canvas_basic_editing() {
    run(|f, cx| {
        duplicate_and_paste(f, cx);
        shortcuts_leave_the_editor_alone(f, cx);
        arrows_and_arrange(f, cx);
        detail_and_rename(f, cx);
        group_collapse_undo(f, cx);
        keyboard_menu(f, cx);
        new_table_name_by_keyboard(f, cx);
        viewer_is_read_only(f, cx);
        configurable_bars(f, cx);
        diff_panel_actions(f, cx);
        // por último: abre uma segunda aba
        acp_writes_follow_the_buffer(f, cx);
    });
}

/// Agente ACP: lê a edição feita durante o turno, grava na aba do arquivo mesmo com outra aba
/// ativa, a escrita é um passo próprio de desfazer, o Viewer recebe erro e Enter em Busy não
/// envia.
fn acp_writes_follow_the_buffer(f: &Fixture, cx: &mut App) {
    use acp_client::{ConnectionState, WorkspaceFileHooks as _};
    let canonical = std::fs::canonicalize(&f.dbml).unwrap();
    let hooks = f.shell.read(cx).acp_bridge.file_hooks();
    let tab = |cx: &App| {
        let shell = f.shell.read(cx);
        let doc = shell
            .docs
            .iter()
            .find(|d| d.path.as_deref() == Some(f.dbml.as_path()))
            .unwrap();
        doc.editor.read(cx).value().to_string()
    };

    // o usuário digita durante o turno; o agente lê o buffer, não o disco
    let typed = format!("{SRC}\nTable typed {{\n  id int\n}}\n");
    f.update(cx, |shell, window, cx| {
        let editor = shell.doc().unwrap().editor.clone();
        editor.update(cx, |e, cx| e.replace_all(typed.clone(), window, cx));
    });
    let read = hooks.read_text_file(&canonical).unwrap().unwrap();
    assert_eq!(read, typed);

    // outra aba fica ativa antes de a escrita chegar
    let other = f.dbml.with_file_name("other.dbml");
    let other_src = "Table other {\n  id int\n}\n";
    std::fs::write(&other, other_src).unwrap();
    f.update(cx, |shell, window, cx| {
        shell.add_doc(
            other_src.into(),
            Some(other.clone()),
            "other.dbml".into(),
            window,
            cx,
        );
    });
    let written = format!("{read}\nTable by_agent {{\n  id int\n}}\n");
    assert!(hooks.write_text_file(&canonical, &written).unwrap());
    f.update(cx, |shell, window, cx| {
        assert!(shell.apply_acp_pending_writes(window, cx));
    });
    assert_eq!(tab(cx), written, "a aba do arquivo recebe a escrita");
    assert_eq!(f.text(cx), other_src, "a aba ativa não muda");

    // desfazer na aba do arquivo volta à edição do usuário, sem perdê-la
    f.update(cx, |shell, window, cx| {
        shell.active = shell
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(f.dbml.as_path()))
            .unwrap();
        shell.undo(&Undo, window, cx);
    });
    assert_eq!(tab(cx), typed);

    // Viewer: erro ao agente e nada muda
    f.update(cx, |shell, _, _| {
        shell.collab_bridge.set_viewer_for_test(true);
        shell.collab_doc_id = shell.doc().map(|d| d.id);
        shell.sync_acp_docs();
    });
    assert!(hooks.write_text_file(&canonical, "Table x {}").is_err());
    f.update(cx, |shell, window, cx| {
        assert!(!shell.apply_acp_pending_writes(window, cx));
        shell.collab_bridge.set_viewer_for_test(false);
        shell.collab_doc_id = None;
        shell.sync_acp_docs();
    });
    assert_eq!(tab(cx), typed);

    // Busy: Enter não manda um segundo prompt e o texto fica no composer
    f.update(cx, |shell, window, cx| {
        shell.ensure_acp_inputs(window, cx);
        let input = shell.acp_prompt_input.clone().unwrap();
        input.update(cx, |s, cx| s.set_value("de novo", window, cx));
        shell.acp_bridge.state = ConnectionState::Busy;
        shell.acp_send_prompt(window, cx);
        assert_eq!(shell.acp_bridge.messages.len(), 0);
        assert!(shell.acp_bridge.last_error.is_none());
        assert_eq!(input.read(cx).value().as_ref(), "de novo");
        shell.acp_bridge.state = ConnectionState::Disconnected;
    });
}

/// Barras configuráveis: comandos salvam `settings.txt`, a alça focada aceita `Shift+Setas` e
/// `Enter`, e nada disso toca o DBML.
fn configurable_bars(f: &Fixture, cx: &mut App) {
    use crate::bars::{BarsLayout, RailButton, RailSide, ToolsDock};
    let text = f.text(cx);
    let disk = std::fs::read_to_string(&f.dbml).unwrap();
    let dispatch = |cx: &mut App, action: Box<dyn Action>| {
        f.update(cx, |_, window, cx| window.dispatch_action(action, cx));
        f.draw(cx);
    };
    f.focus_canvas(cx);
    dispatch(cx, Box::new(MoveRail(RailSide::Right)));
    dispatch(cx, Box::new(MoveTools(ToolsDock::Bottom)));
    dispatch(cx, Box::new(ToggleRailButton(RailButton::Import)));
    let saved = crate::settings::load();
    assert_eq!(saved.rail_side, RailSide::Right);
    assert_eq!(saved.tools_dock, ToolsDock::Bottom);
    assert_eq!(saved.rail_hidden, vec![RailButton::Import]);
    let diagram = |cx: &App| f.shell.read(cx).doc().unwrap().diagram.clone();
    assert_eq!(
        diagram(cx).read(cx).tools_layout_for_test(),
        (ToolsDock::Bottom, false)
    );

    // alça focada: Shift+↑ leva ao topo e Enter recolhe
    f.update(cx, |shell, window, cx| {
        let d = shell.doc().unwrap().diagram.clone();
        let grip = d.read(cx).tools_grip_focus_for_test();
        window.focus(&grip, cx);
    });
    f.draw(cx);
    f.keys(cx, "shift-up");
    assert_eq!(f.shell.read(cx).bars.tools_dock, ToolsDock::Top);
    f.keys(cx, "enter");
    assert!(f.shell.read(cx).bars.tools_collapsed);
    assert_eq!(
        diagram(cx).read(cx).tools_layout_for_test(),
        (ToolsDock::Top, true)
    );
    // o foco fica no botão recolhido: Enter expande de novo
    f.keys(cx, "enter");
    assert!(!f.shell.read(cx).bars.tools_collapsed);

    dispatch(cx, Box::new(ResetBarsLayout));
    assert_eq!(f.shell.read(cx).bars, BarsLayout::default());
    let saved = crate::settings::load();
    assert_eq!(saved.rail_side, RailSide::Left);
    assert!(saved.rail_hidden.is_empty() && !saved.tools_collapsed);
    // preferências de layout nunca tocam o documento
    assert_eq!(f.text(cx), text);
    assert_eq!(std::fs::read_to_string(&f.dbml).unwrap(), disk);
}

fn duplicate_and_paste(f: &Fixture, cx: &mut App) {
    f.focus_canvas(cx);
    f.select(cx, &["a", "b"]);
    // duplicar várias: texto, posições e seleção voltam com um único desfazer
    f.keys(cx, "ctrl-d");
    assert_eq!(f.selection(cx), ["a_copy", "b_copy"]);
    assert_eq!(f.table_count(cx), 5);
    assert_eq!(f.pos(cx, "a_copy"), (32., 32.));
    assert_eq!(f.pos(cx, "b_copy"), (532., 72.));
    assert!(f.text(cx).contains("a_copy.id"), "{}", f.text(cx));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.text(cx), SRC);
    assert_eq!(f.selection(cx), ["a", "b"]);
    assert_eq!(f.pos(cx, "a"), (0., 0.));

    // copiar e colar no mesmo documento: cascata a cada colagem
    let clip = f
        .update(cx, |shell, _, cx| shell.selected_tables_dbml(cx))
        .unwrap();
    assert!(clip.contains("Table a") && !clip.contains("Table c"));
    for at in [(32., 32.), (64., 64.)] {
        f.update(cx, |shell, window, cx| shell.paste_dbml(&clip, window, cx));
        let first = f.selection(cx)[0].clone();
        assert_eq!(f.pos(cx, &first), at);
    }
    assert_eq!(f.table_count(cx), 7);
    f.keys(cx, "ctrl-z ctrl-z");
    assert_eq!(f.text(cx), SRC);

    // tabela que não existe aqui: colocação automática, sem cair sobre um cartão
    f.update(cx, |shell, window, cx| {
        shell.paste_dbml("Table outra {\n  id int\n}\n", window, cx);
    });
    assert_eq!(f.selection(cx), ["outra"]);
    let (x, y) = f.pos(cx, "outra");
    for name in ["a", "b", "c"] {
        let p = f.pos(cx, name);
        assert!((x - p.0).abs() >= layout::CARD_W || (y - p.1).abs() >= layout::HEADER_H);
    }
    f.keys(cx, "ctrl-z");

    // texto sem tabela: nada muda
    f.update(cx, |shell, window, cx| {
        shell.paste_dbml("olá, mundo", window, cx);
        shell.paste_dbml("", window, cx);
    });
    assert_eq!(f.text(cx), SRC);

    // recortar exclui as tabelas em um passo só
    f.select(cx, &["b", "c"]);
    f.keys(cx, "ctrl-x");
    assert_eq!(f.table_count(cx), 1);
    f.keys(cx, "ctrl-z");
    assert_eq!(f.text(cx), SRC);
    // sem seleção não há o que recortar
    f.select(cx, &[]);
    f.keys(cx, "ctrl-x");
    assert_eq!(f.text(cx), SRC);
    f.keys(cx, "ctrl-a");
    assert_eq!(f.selection(cx), ["a", "b", "c"]);
}

fn shortcuts_leave_the_editor_alone(f: &Fixture, cx: &mut App) {
    f.select(cx, &["a"]);
    f.update(cx, |shell, window, cx| {
        shell.editor_open = true;
        let editor = shell.doc().unwrap().editor.clone();
        editor.update(cx, |e, cx| e.focus(window, cx));
        cx.notify();
    });
    f.draw(cx);
    f.draw(cx);
    f.keys(cx, "ctrl-a ctrl-c ctrl-d ctrl-v right shift-f10");
    assert_eq!(f.selection(cx), ["a"], "a seleção do canvas não muda");
    assert_eq!(f.pos(cx, "a"), (0., 0.));
    assert_eq!(f.table_count(cx), 3);
    // Ctrl+A selecionou o texto do editor: recortar o esvazia, sem passar pelo canvas
    f.keys(cx, "ctrl-a ctrl-x");
    assert_eq!(f.text(cx), "");
    f.keys(cx, "ctrl-z");
    assert_eq!(f.text(cx), SRC);
    f.update(cx, |shell, _, cx| {
        shell.editor_open = false;
        cx.notify();
    });
    f.draw(cx);
}

fn arrows_and_arrange(f: &Fixture, cx: &mut App) {
    f.focus_canvas(cx);
    f.select(cx, &["a", "b"]);
    f.keys(cx, "right shift-down");
    assert_eq!(f.pos(cx, "a"), (NUDGE_STEP, NUDGE_FINE_STEP));
    assert_eq!(f.pos(cx, "b"), (500. + NUDGE_STEP, 40. + NUDGE_FINE_STEP));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.pos(cx, "a"), (NUDGE_STEP, 0.));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.pos(cx, "a"), (0., 0.));

    let arrange = |f: &Fixture, cx: &mut App, how| {
        f.update(cx, |shell, window, cx| {
            shell.arrange_tables(&ArrangeTables(how), window, cx);
        });
        f.draw(cx);
    };
    f.select(cx, &["a", "b"]);
    arrange(f, cx, layout::Arrange::Top);
    assert_eq!(f.pos(cx, "b"), (500., 0.));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.pos(cx, "b"), (500., 40.));
    // distribuir precisa de três
    arrange(f, cx, layout::Arrange::DistributeX);
    assert_eq!(f.pos(cx, "b"), (500., 40.));
    f.select(cx, &["a", "b", "c"]);
    arrange(f, cx, layout::Arrange::DistributeX);
    assert_eq!(f.pos(cx, "b"), (600., 40.));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.pos(cx, "b"), (500., 40.));
}

fn detail_and_rename(f: &Fixture, cx: &mut App) {
    let sidecar = f.dbml.with_file_name("schema.dbml.layout.json");
    std::fs::write(&sidecar, r#"{"viewport":{"zoom":2}}"#).unwrap();
    let saved = |f: &Fixture| crate::session::load_detail(&f.dbml);
    f.focus_canvas(cx);
    f.select(cx, &["a"]);
    f.keys(cx, "c");
    assert_eq!(saved(f).tables.get("a"), Some(&DetailLevel::Keys));
    f.keys(cx, "c");
    assert_eq!(saved(f).tables.get("a"), Some(&DetailLevel::Header));
    f.keys(cx, "ctrl-z");
    assert_eq!(saved(f).tables.get("a"), Some(&DetailLevel::Keys));

    // renomear leva posição e detalhe; desfazer devolve os dois
    f.update(cx, |shell, window, cx| {
        shell.with_diagram(cx, |d| d.merge_positions_for_test(&[("a", 7., 9.)]));
        shell.rename_table("a", "novo", window, cx);
    });
    assert_eq!(f.pos(cx, "novo"), (7., 9.));
    assert_eq!(f.selection(cx), ["novo"]);
    assert_eq!(saved(f).tables.len(), 1);
    assert_eq!(saved(f).tables.get("novo"), Some(&DetailLevel::Keys));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.pos(cx, "a"), (7., 9.));
    assert_eq!(saved(f).tables.get("a"), Some(&DetailLevel::Keys));

    // de volta a todas as colunas: a chave sai e o resto do sidecar fica
    f.keys(cx, "c c");
    let text = std::fs::read_to_string(&sidecar).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json.get("detail"), None);
    assert_eq!(json["viewport"]["zoom"], 2);
    assert_eq!(f.text(cx), SRC);
}

fn keyboard_menu(f: &Fixture, cx: &mut App) {
    let open = |f: &Fixture, cx: &App| {
        let shell = f.shell.read(cx);
        shell.doc().unwrap().diagram.read(cx).context_menu_open()
    };
    f.focus_canvas(cx);
    f.select(cx, &["a"]);
    f.keys(cx, "shift-f10");
    assert!(open(f, cx));
    f.keys(cx, "escape");
    assert!(!open(f, cx));
    // Menu, quarto item (Duplicar), Enter
    f.keys(cx, "menu down down down down enter");
    assert!(!open(f, cx));
    assert_eq!(f.selection(cx), ["a_copy"]);
    f.keys(cx, "ctrl-z");
    assert_eq!(f.text(cx), SRC);
}

/// #264: `T` no canvas cria a tabela e o nome no inspector recebe o teclado sem clique.
/// Esc cancela a renomeação e devolve o foco ao canvas.
fn new_table_name_by_keyboard(f: &Fixture, cx: &mut App) {
    let canvas_focused = |f: &Fixture, cx: &mut App| {
        f.update(cx, |shell, window, cx| {
            let handle = shell.doc().unwrap().diagram.read(cx).focus_handle(cx);
            handle.is_focused(window)
        })
    };
    let tables = |f: &Fixture, cx: &App| {
        dbml_analysis::analyze(&f.text(cx))
            .tables
            .iter()
            .map(|t| t.name.clone())
            .collect::<Vec<_>>()
    };
    // com animação, como no app real: o inspector escondido (nada selecionado) só entra aos poucos
    cx.set_reduce_motion(false);
    let hide_inspector = |f: &Fixture, cx: &mut App| {
        f.focus_canvas(cx);
        f.select(cx, &[]);
        std::thread::sleep(crate::motion::SLOW * 2);
        f.draw(cx);
        f.draw(cx);
    };
    hide_inspector(f, cx);
    f.keys(cx, "t");
    assert!(tables(f, cx).contains(&NEW_TABLE_NAME.to_string()));
    let input_focused = f.update(cx, |shell, window, cx| {
        let (_, state, _) = shell.editing.as_ref().unwrap();
        // foco no quadro desenhado, não só pedido
        window.focused(cx) == Some(state.read(cx).focus_handle(cx))
    });
    assert!(input_focused, "o campo de nome deve ter o foco após T");
    f.keys(cx, "ctrl-a p a g a m e n t o s enter");
    let names = tables(f, cx);
    assert!(names.contains(&"pagamentos".to_string()), "{names:?}");
    assert!(!names.contains(&NEW_TABLE_NAME.to_string()), "{names:?}");
    f.focus_canvas(cx);
    f.keys(cx, "ctrl-z ctrl-z");
    assert_eq!(f.text(cx), SRC);

    // Esc: o nome padrão fica e o canvas volta a ter o foco
    hide_inspector(f, cx);
    f.keys(cx, "t");
    f.keys(cx, "ctrl-a x escape");
    let names = tables(f, cx);
    assert!(names.contains(&NEW_TABLE_NAME.to_string()), "{names:?}");
    assert!(f.shell.read(cx).editing.is_none());
    assert!(canvas_focused(f, cx));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.text(cx), SRC);
    cx.set_reduce_motion(true);
}

/// Viewer da sala: copiar e selecionar tudo valem; mover, alinhar, colar e recortar não.
fn viewer_is_read_only(f: &Fixture, cx: &mut App) {
    f.focus_canvas(cx);
    f.update(cx, |shell, _, cx| {
        let diagram = shell.doc().unwrap().diagram.clone();
        diagram.update(cx, |d, cx| {
            d.set_collab_state(true, true, false, Vec::new(), cx);
        });
    });
    let before = f.pos(cx, "a");
    f.keys(cx, "ctrl-a right");
    assert_eq!(f.selection(cx).len(), 3);
    assert_eq!(f.pos(cx, "a"), before);
    f.update(cx, |shell, _, cx| {
        assert!(shell.selected_tables_dbml(cx).is_some());
        let diagram = shell.doc().unwrap().diagram.clone();
        diagram.update(cx, |d, cx| {
            d.arrange_selection(layout::Arrange::Left, cx);
        });
    });
    assert_eq!(f.pos(cx, "a"), before);
}

/// Ações do painel Comparar: o clique do botão vira `window.dispatch_action`, que roda dentro
/// da própria janela. O repasse global (`register_global_actions`) não alcança o shell ali
/// (`win.update` aninhado falha calado), então toda ação precisa de `on_action` no `#shell`.
fn diff_panel_actions(f: &Fixture, cx: &mut App) {
    let dispatch = |cx: &mut App, action: Box<dyn Action>| {
        f.update(cx, |_, window, cx| window.dispatch_action(action, cx));
        f.draw(cx);
    };
    let diagram = |cx: &App| f.shell.read(cx).doc().unwrap().diagram.clone();
    f.focus_canvas(cx);
    // o banco tem a tabela `d`, que o modelo ainda não tem
    let db = format!("{SRC}\nTable d {{\n  id int [pk]\n}}\n");
    f.update(cx, |shell, _, cx| {
        let database = crate::canvas::DatabaseSource {
            label: "banco.sqlite".into(),
            dialect: dbml_analysis::SqlDialect::Sqlite,
            schemas: Vec::new(),
        };
        shell.start_database_diff(&db, database, cx);
    });
    f.draw(cx);
    assert!(diagram(cx).read(cx).diff_database().is_some());

    dispatch(cx, Box::new(GenerateMigration));
    assert!(diagram(cx).read(cx).migration_script().is_some());
    f.update(cx, |shell, _, cx| {
        shell.with_diagram(cx, |d| {
            d.close_migration();
        });
    });

    dispatch(cx, Box::new(BringAllDiffChanges));
    assert!(f.text(cx).contains("Table d"), "{}", f.text(cx));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.text(cx), SRC);

    // um item só: o cursor da lista escolhe o que vem
    f.update(cx, |shell, _, cx| {
        shell.with_diagram(cx, |d| d.step_diff(true));
    });
    dispatch(cx, Box::new(BringDiffChange));
    assert!(f.text(cx).contains("Table d"), "{}", f.text(cx));
    f.keys(cx, "ctrl-z");
    assert_eq!(f.text(cx), SRC);

    let lineage = diagram(cx).read(cx).show_lineage;
    dispatch(cx, Box::new(ToggleLineage));
    assert_eq!(diagram(cx).read(cx).show_lineage, !lineage);
    dispatch(cx, Box::new(ToggleLineage));

    f.update(cx, |shell, _, cx| {
        shell.with_diagram(cx, Diagram::exit_diff);
    });
    f.draw(cx);
}

/// Undo do recolhimento restaura a seleção anterior (Item 7) e undo de texto que devolve uma
/// tabela a um grupo recolhido não o reexpande (Item 6).
fn group_collapse_undo(f: &Fixture, cx: &mut App) {
    let with_group = format!("{SRC}\nTableGroup g {{\n  a\n  b\n}}\n");
    let without_b = format!("{SRC}\nTableGroup g {{\n  a\n}}\n");
    let diagram = |cx: &App| f.shell.read(cx).doc().unwrap().diagram.clone();
    f.focus_canvas(cx);

    // adiciona o grupo `g { a, b }`
    let wg = with_group.clone();
    f.update(cx, |shell, window, cx| {
        shell.edit_text(false, window, cx, |_| Some(wg));
    });
    f.draw(cx);

    // seleciona `a` e `b`, recolhe o grupo e desfaz: a seleção anterior volta intacta
    f.select(cx, &["a", "b"]);
    f.keys(cx, "shift-k");
    f.draw(cx);
    assert!(diagram(cx).read(cx).collapsed_groups().contains("g"));
    assert_eq!(f.selection(cx), Vec::<String>::new());
    f.keys(cx, "ctrl-z");
    f.draw(cx);
    assert!(diagram(cx).read(cx).collapsed_groups().is_empty());
    assert_eq!(f.selection(cx), ["a", "b"]);

    // recolhe novamente, remove `b` do grupo no texto e desfaz o texto: `g` permanece recolhido
    f.keys(cx, "shift-k");
    f.draw(cx);
    assert!(diagram(cx).read(cx).collapsed_groups().contains("g"));
    let wb = without_b.clone();
    f.update(cx, |shell, window, cx| {
        shell.edit_text(false, window, cx, |_| Some(wb));
    });
    f.draw(cx);
    assert!(diagram(cx).read(cx).collapsed_groups().contains("g"));
    f.keys(cx, "ctrl-z");
    f.draw(cx);
    assert_eq!(f.text(cx), with_group);
    assert!(
        diagram(cx).read(cx).collapsed_groups().contains("g"),
        "undo de texto não pode reexpandir o grupo recolhido"
    );

    // limpa o estado de teste voltando ao SRC original
    f.keys(cx, "ctrl-z ctrl-z");
    f.draw(cx);
    assert_eq!(f.text(cx), SRC);
    assert!(diagram(cx).read(cx).collapsed_groups().is_empty());
}
