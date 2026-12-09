//! Entrada do canvas: roda, pinça, teclado, mouse, fim de arrasto e menu de contexto.

use crate::actions::{self, *};
use crate::glass::FONT_MONO;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;

use layout::{CARD_W, card_h};

use super::layout_routing::enum_key;
use super::{CtxOn, Diagram, DiagramEvent, Drag, Tool};

impl Diagram {
    /// Raiz do canvas com os manipuladores de entrada (roda, pinça, teclado e mouse).
    pub(super) fn input_root(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("diagram")
            .role(Role::Group)
            .aria_label(crate::i18n::t("Diagrama"))
            .key_context(actions::CANVAS)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(match (&self.drag, self.tool) {
                (Some(Drag::Pan { .. }), _) => CursorStyle::ClosedHand,
                (_, Tool::Hand) => CursorStyle::OpenHand,
                _ if self.space => CursorStyle::OpenHand,
                _ => CursorStyle::Arrow,
            })
            // roda: move a vista (Shift = horizontal); Ctrl+roda: zoom no cursor (como no Figma)
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            // pinça do touchpad: Windows (DirectManipulation), macOS e Wayland mandam PinchEvent, não Ctrl+roda
            .on_pinch(cx.listener(Self::on_pinch))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_key_up(cx.listener(Self::on_key_up))
            // botão do meio: mover a vista em qualquer ferramenta
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_middle_mouse_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_left_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx)),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx)),
            )
            // botão direito: seleciona a tabela sob o cursor (o menu de contexto lê o alvo)
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_mouse_down))
    }

    pub(super) fn on_scroll_wheel(
        &mut self,
        e: &ScrollWheelEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.viewport_motion = None;
        let d = e.delta.pixel_delta(px(24.));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        if e.modifiers.control || e.modifiers.platform {
            let cur = self.to_local(e.position);
            self.zoom_at(cur, (1. + dy * 0.0025).clamp(0.5, 2.));
        } else if e.modifiers.shift && dx == 0. {
            self.pan.0 += dy;
        } else {
            self.pan.0 += dx;
            self.pan.1 += dy;
        }
        cx.notify();
    }

    pub(super) fn on_pinch(&mut self, e: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        let cur = self.to_local(e.position);
        self.zoom_at(cur, (1. + e.delta).clamp(0.5, 2.));
        cx.notify();
    }

    pub(super) fn on_key_down(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key == "space" && !self.space {
            self.space = true;
            cx.notify();
        }
        // setas com relação selecionada: movem a alça 8 (Shift = 1) unidades de mundo
        let step = if e.keystroke.modifiers.shift { 1. } else { 8. };
        let d = match e.keystroke.key.as_str() {
            "left" => (-step, 0.),
            "right" => (step, 0.),
            "up" => (0., -step),
            "down" => (0., step),
            _ => return,
        };
        if self.drag.is_none() && !self.layout_locked() && self.selected_edge().is_some() {
            let before = self.edges.clone();
            self.move_edge(d.0, d.1);
            cx.emit(DiagramEvent::EdgesChanged(before));
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn on_key_up(&mut self, e: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key == "space" {
            self.space = false;
            cx.notify();
        }
    }

    pub(super) fn on_middle_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.interrupt_motion();
        window.focus(&self.focus, cx);
        self.drag = Some(Drag::Pan { last: e.position });
        cx.notify();
    }

    pub(super) fn on_left_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.interrupt_motion();
        window.focus(&self.focus, cx);
        // modo Comparar é somente leitura: arrastar em qualquer lugar move a vista
        if self.tool == Tool::Hand || self.space || self.diff.is_some() {
            self.drag = Some(Drag::Pan { last: e.position });
        } else {
            let at = self.to_world(e.position);
            // Viewer: a alça não arrasta (`begin_drag` recusa) e o clique segue para a seleção
            if self.on_edge_handle(at)
                && self.begin_drag(Drag::Edge {
                    last: at,
                    start: self.edges.clone(),
                })
            {
                cx.notify();
                return;
            }
            if let Some(hit_ref) = self.ref_at(at) {
                self.selected = None;
                self.multi.clear();
                self.selected_ref = Some(hit_ref);
                cx.notify();
                return;
            }
            // arrastar no vazio = seleção por retângulo (Shift soma à seleção)
            if !e.modifiers.shift {
                self.selected = None;
                self.selected_ref = None;
                self.multi.clear();
                self.focus_mode = false;
                self.highlighted_column = None;
            }
            self.drag = Some(Drag::Marquee { start: at, now: at });
        }
        cx.notify();
    }

    pub(super) fn on_mouse_move(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.to_world(e.position);
        // só registra: a ponte da sala lê a cada tick (sem re-render por movimento)
        self.local_cursor = Some(now);
        if self.drag_move(now, e.position) {
            cx.notify();
        }
    }

    /// Aplica o movimento do arrasto em curso (`now` em mundo, `screen` em px da janela).
    /// Devolve `true` se algo mudou. Defesa em profundidade: arrasto que muta o diagrama é
    /// descartado sem efeito quando o Viewer está ativo.
    pub(super) fn drag_move(&mut self, now: (f32, f32), screen: Point<Pixels>) -> bool {
        if self.layout_locked() && self.drag.as_ref().is_some_and(Drag::mutates) {
            self.drag = None;
            return false;
        }
        match &mut self.drag {
            Some(Drag::Group { name, last }) => {
                let (dx, dy) = (now.0 - last.0, now.1 - last.1);
                *last = now;
                let members = self
                    .schema
                    .groups
                    .iter()
                    .find(|g| &g.name == name)
                    .map(|g| g.tables.clone())
                    .unwrap_or_default();
                for t in members {
                    if let Some(p) = self.pos.get_mut(&t) {
                        p.0 += dx;
                        p.1 += dy;
                    }
                }
            }
            Some(Drag::Cards { last }) => {
                // move todas as tabelas selecionadas juntas
                let (dx, dy) = (now.0 - last.0, now.1 - last.1);
                *last = now;
                for t in self.selected.iter().chain(&self.multi) {
                    if let Some(p) = self.pos.get_mut(t) {
                        p.0 += dx;
                        p.1 += dy;
                    }
                }
            }
            Some(Drag::Enum { name, last }) => {
                let (dx, dy) = (now.0 - last.0, now.1 - last.1);
                *last = now;
                let key = self
                    .schema
                    .enums
                    .iter()
                    .find(|e| e.name == *name)
                    .map_or_else(|| format!("enum:{name}"), enum_key);
                if let Some(p) = self.pos.get_mut(&key) {
                    p.0 += dx;
                    p.1 += dy;
                }
            }
            Some(Drag::Edge { last, .. }) => {
                let (dx, dy) = (now.0 - last.0, now.1 - last.1);
                *last = now;
                self.move_edge(dx, dy);
            }
            Some(Drag::Marquee { now: n, .. } | Drag::Link { now: n, .. }) => *n = now,
            Some(Drag::Pan { last }) => {
                self.pan.0 += f32::from(screen.x - last.x);
                self.pan.1 += f32::from(screen.y - last.y);
                *last = screen;
            }
            Some(Drag::Minimap { grab }) => {
                let grab = *grab;
                self.pan_from_minimap(screen, grab);
            }
            None => return false,
        }
        true
    }

    pub(super) fn on_right_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.diff.is_some() {
            return;
        }
        self.interrupt_motion();
        window.focus(&self.focus, cx);
        let at = self.to_world(e.position);
        let hit = self.table_at(at).map(|(t, _)| t);
        if let Some(t) = &hit
            && !self.is_selected(t)
        {
            self.selected = Some(t.clone());
            self.multi.clear();
            self.selected_enum = None;
            self.selected_ref = None;
            cx.emit(DiagramEvent::Select(t.clone()));
        }
        self.ctx_on = if hit.is_some() {
            CtxOn::Table
        } else if let Some(r) = self.ref_at(at) {
            self.selected = None;
            self.multi.clear();
            self.selected_enum = None;
            self.selected_ref = Some(r);
            CtxOn::Edge
        } else {
            CtxOn::Background
        };
        self.open_context_menu(e.position, window, cx);
        cx.notify();
    }

    pub(super) fn end_drag(&mut self, cx: &mut Context<Self>) {
        // Viewer: um arrasto mutante que escapou do gate é desfeito sem emitir eventos
        if self.layout_locked() && self.drag.as_ref().is_some_and(Drag::mutates) {
            if let Some(old_pos) = self.drag_start_pos.take() {
                self.pos = old_pos;
            }
            if let Some(Drag::Edge { start, .. }) = self.drag.take() {
                self.edges = start;
            }
            self.drag = None;
            cx.notify();
            return;
        }
        if let Some(old_pos) = self.drag_start_pos.take()
            && old_pos != self.pos
        {
            cx.emit(DiagramEvent::PositionsChanged(old_pos));
        }
        if let Some(Drag::Link { from, now }) = &self.drag
            && let Some(to) = self.link_target(from, *now)
        {
            cx.emit(DiagramEvent::CreateRef {
                from: from.clone(),
                to,
            });
        }
        if let Some(Drag::Edge { start, .. }) = &self.drag
            && *start != self.edges
        {
            cx.emit(DiagramEvent::EdgesChanged(start.clone()));
        }
        if let Some(Drag::Marquee { start, now }) = self.drag.take() {
            let (x0, x1) = (start.0.min(now.0), start.0.max(now.0));
            let (y0, y1) = (start.1.min(now.1), start.1.max(now.1));
            if x1 - x0 > 2. || y1 - y0 > 2. {
                for t in &self.schema.tables {
                    let qname = t.qualified_name();
                    let Some(&(x, y)) = self.pos.get(&qname) else {
                        continue;
                    };
                    let hit =
                        x < x1 && x + CARD_W > x0 && y < y1 && y + card_h(t.columns.len()) > y0;
                    if hit && !self.is_selected(&qname) {
                        if self.selected.is_none() {
                            self.selected = Some(qname);
                        } else {
                            self.multi.push(qname);
                        }
                    }
                }
            }
        }
        self.drag = None;
        cx.notify();
    }

    pub(super) fn open_context_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(g) = self.glass else { return };
        let (on, focus) = (self.ctx_on, self.focus.clone());
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let mut menu = menu.action_context(focus.clone()).min_w(px(220.));
            for item in context_menu_items(on) {
                menu = match item {
                    None => menu.separator(),
                    Some((label, keys, action, danger)) => {
                        menu.menu_element(action, move |_, _| {
                            div()
                                .h(px(30.))
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(16.))
                                .text_color(if danger { g.danger } else { g.text })
                                .child(label)
                                .child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(11.))
                                        .text_color(g.text_faint)
                                        .child(keys),
                                )
                        })
                    }
                };
            }
            menu
        });
        self.context_subscription =
            Some(
                cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
                    this.context_menu = None;
                    cx.notify();
                }),
            );
        menu.focus_handle(cx).focus(window, cx);
        self.context_menu = Some((menu, position));
    }
}

/// Item do menu de contexto: (rótulo, atalho exibido, ação, destrutivo). `None` = separador.
pub(super) type CtxItem = Option<(&'static str, &'static str, Box<dyn Action>, bool)>;

/// Itens do menu de contexto do canvas, sobre uma tabela, uma relação ou o fundo. Ponto de
/// extensão: itens novos (ex.: "Duplicate", "View in DBML") entram só nesta lista.
pub(super) fn context_menu_items(on: CtxOn) -> Vec<CtxItem> {
    let it = |label, keys, action: Box<dyn Action>| Some((label, keys, action, false));
    if on == CtxOn::Edge {
        return vec![
            it(
                crate::i18n::t("Relação: reta/curva"),
                "",
                Box::new(ToggleEdgeStraight),
            ),
            it(
                crate::i18n::t("Relação: restaurar curva automática"),
                "",
                Box::new(ResetEdgeCurve),
            ),
        ];
    }
    if on == CtxOn::Table {
        vec![
            it(crate::i18n::t("Renomear"), "F2", Box::new(RenameSelected)),
            it(
                crate::i18n::t("Duplicar"),
                "Ctrl+D",
                Box::new(DuplicateTable),
            ),
            it(
                crate::i18n::t("Ver no DBML"),
                "Ctrl+Alt+D",
                Box::new(RevealInDbml),
            ),
            it(
                crate::i18n::t("Agrupar tabelas selecionadas"),
                "Ctrl+G",
                Box::new(GroupSelection),
            ),
            it(
                crate::i18n::t("Desagrupar"),
                "Ctrl+Shift+G",
                Box::new(UngroupSelection),
            ),
            None,
            Some((
                crate::i18n::t("Excluir tabela"),
                "Delete",
                Box::new(DeleteSelection),
                true,
            )),
        ]
    } else {
        vec![
            it(crate::i18n::t("Nova tabela"), "T", Box::new(NewTable)),
            it(crate::i18n::t("Novo enum"), "E", Box::new(NewEnum)),
            it("Auto-layout", "Ctrl+L", Box::new(Relayout)),
            it(crate::i18n::t("Ajustar à tela"), "", Box::new(FitView)),
            it(
                crate::i18n::t("Alternar editor DBML"),
                "Ctrl+E",
                Box::new(ToggleEditor),
            ),
        ]
    }
}
