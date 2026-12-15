//! Popover Aparência do rail: tema, idioma, escala da interface, painéis e auto-update.

use super::*;

impl Shell {
    /// Botão Aparência do rail + popover de 310px: tema, escala da interface e painéis.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI popover builder; splitting obscures menu hierarchy."
    )]
    pub(super) fn appearance_popover(&self, g: &Glass, cx: &mut Context<Self>) -> Popover {
        let g = *g;
        let (mode, ui_scale, auto_hide) = (self.mode, self.ui_scale, self.inspector_auto_hide);
        let (auto_update, update_note) = (
            self.auto_update,
            self.updates.disabled_note().map(|note| note.resolve()),
        );
        let shell = cx.entity().downgrade();
        let on_open = shell.clone();
        let epoch = self.popover_epoch;
        Popover::new("rail-appearance-pop")
            // abre para dentro da janela: à esquerda do rail quando ele está à direita
            .anchor(if self.bars.rail_side.is_right() {
                Anchor::BottomRight
            } else {
                Anchor::BottomLeft
            })
            .offset(px(8.))
            .appearance(false)
            .on_open_change(move |open, _, cx| {
                if *open {
                    _ = on_open.update(cx, |s, cx| {
                        s.popover_epoch = s.popover_epoch.wrapping_add(1);
                        cx.notify();
                    });
                }
            })
            .trigger(
                // mesmo estilo dos demais botões do rail (34x34, raio 9, ícone 17px)
                Button::new("rail-appearance")
                    .ghost()
                    .w(px(34.))
                    .h(px(34.))
                    .rounded(px(9.))
                    .icon(
                        Icon::new(IconName::Palette)
                            .size(px(17.))
                            .text_color(g.text_faint),
                    )
                    .tooltip(crate::i18n::t("Aparência")),
            )
            .content(move |_, _, _| {
                // rótulo em caixa alta com dica de atalho à direita
                let label = |text: &'static str, hint: &'static str| {
                    div()
                        .flex()
                        .items_center()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(g.text_faint)
                        .child(crate::i18n::t(text))
                        .child(div().flex_1())
                        .child(
                            div()
                                .font_family(FONT_MONO)
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .child(hint),
                        )
                };
                // segmentado: item ativo em `sel` (tema, escala)
                let seg =
                    |id: &'static str, text: &'static str, icon: Option<IconName>, on: bool| {
                        div()
                            .id(id)
                            .role(Role::Button)
                            .h(px(28.))
                            .flex_1()
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(7.))
                            .text_size(px(12.5))
                            .text_color(g.text_faint)
                            .when(!on, gpui_kit::Styled::cursor_pointer)
                            .children(icon.map(|i| Icon::new(i).size(px(13.))))
                            .child(crate::i18n::t(text))
                    };
                let selected = |id: &'static str, on: bool, el| {
                    motion::animate(
                        (ElementId::from(id), "active"),
                        f32::from(on),
                        el,
                        move |el: Stateful<Div>, t| {
                            el.bg(g.sel.opacity(t))
                                .text_color(motion::color(g.text_faint, g.text, t))
                                .shadow(
                                    sel_shadow(g.mode)
                                        .into_iter()
                                        .map(|mut s| {
                                            s.color = s.color.opacity(t);
                                            s
                                        })
                                        .collect::<Vec<_>>(),
                                )
                        },
                    )
                };
                let track = || {
                    div()
                        .flex()
                        .gap(px(3.))
                        .p(px(3.))
                        .rounded(px(9.))
                        .bg(g.input)
                };
                let theme_opt = |id: &'static str,
                                 text: &'static str,
                                 icon: IconName,
                                 want: Mode,
                                 action: Box<dyn Action>| {
                    selected(
                        id,
                        mode == want,
                        seg(id, text, Some(icon), mode == want).on_click(move |_, window, cx| {
                            window.dispatch_action(action.boxed_clone(), cx);
                        }),
                    )
                };
                let scale = |id: &'static str, text: &'static str, value: f32| {
                    let shell = shell.clone();
                    let on = (ui_scale - value).abs() < 0.05;
                    selected(
                        id,
                        on,
                        seg(id, text, None, on).on_click(move |_, window, cx| {
                            shell
                                .update(cx, |s, cx| s.set_ui_scale(value, window, cx))
                                .ok();
                        }),
                    )
                };
                let toggle = |id: &'static str,
                              name: &'static str,
                              desc: &'static str,
                              on: bool,
                              action: Box<dyn Action>| {
                    div()
                        .id(id)
                        .role(Role::Switch)
                        .aria_label(crate::i18n::t(name))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(8.))
                        .py(px(7.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(g.hover))
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(action.boxed_clone(), cx);
                        })
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(div().text_size(TEXT_SM).child(crate::i18n::t(name)))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(g.text_faint)
                                        .child(crate::i18n::t(desc)),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .relative()
                                .w(px(30.))
                                .h(px(18.))
                                .rounded(px(9.))
                                .bg(g.edge_strong)
                                .child(motion::animate(
                                    (ElementId::from(id), "knob"),
                                    f32::from(on),
                                    div()
                                        .absolute()
                                        .top(px(2.))
                                        .size(px(14.))
                                        .rounded_full()
                                        .bg(gpui_kit::white()),
                                    |knob, t| knob.left(px(2. + 12. * t)),
                                ))
                                .map(|track| {
                                    motion::animate(
                                        (ElementId::from(id), "track"),
                                        f32::from(on),
                                        track,
                                        move |track, t| {
                                            track.bg(motion::color(g.edge_strong, g.accent, t))
                                        },
                                    )
                                }),
                        )
                };
                motion::enter(
                    ("appearance-enter", epoch),
                    div()
                        .relative()
                        .p(px(6.))
                        .w(px(310.))
                        .rounded(px(12.))
                        .bg(g.modal.alpha(1.))
                        .border_1()
                        .border_color(g.edge_strong)
                        .shadow(elevation(g.mode))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .pt(px(8.))
                                .pb(px(12.))
                                .border_b_1()
                                .border_color(g.edge_soft)
                                .child(
                                    div()
                                        .px(px(8.))
                                        .child(label(crate::i18n::t("TEMA"), "Ctrl T")),
                                )
                                .child(
                                    div().px(px(8.)).child(
                                        track()
                                            .child(theme_opt(
                                                "theme-light",
                                                crate::i18n::t("Claro"),
                                                IconName::Sun,
                                                Mode::Light,
                                                Box::new(ThemeLight),
                                            ))
                                            .child(theme_opt(
                                                "theme-dark",
                                                crate::i18n::t("Escuro"),
                                                IconName::Moon,
                                                Mode::Dark,
                                                Box::new(ThemeDark),
                                            )),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .px(px(8.))
                                .py(px(12.))
                                .border_b_1()
                                .border_color(g.edge_soft)
                                .child(label(crate::i18n::t("IDIOMA"), ""))
                                .child(
                                    track()
                                        .child(selected(
                                            "lang-pt",
                                            crate::i18n::current() == crate::i18n::Lang::PtBr,
                                            seg(
                                                "lang-pt",
                                                "Português",
                                                None,
                                                crate::i18n::current() == crate::i18n::Lang::PtBr,
                                            )
                                            .on_click(
                                                |_, window, cx| {
                                                    window.dispatch_action(
                                                        Box::new(LangPortuguese),
                                                        cx,
                                                    );
                                                },
                                            ),
                                        ))
                                        .child(selected(
                                            "lang-en",
                                            crate::i18n::current() == crate::i18n::Lang::En,
                                            seg(
                                                "lang-en",
                                                "English",
                                                None,
                                                crate::i18n::current() == crate::i18n::Lang::En,
                                            )
                                            .on_click(
                                                |_, window, cx| {
                                                    window
                                                        .dispatch_action(Box::new(LangEnglish), cx);
                                                },
                                            ),
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .px(px(8.))
                                .py(px(12.))
                                .border_b_1()
                                .border_color(g.edge_soft)
                                .child(label(crate::i18n::t("ESCALA DA UI"), "Ctrl Shift = / -"))
                                .child(
                                    track()
                                        .child(scale("scale-100", "100%", 1.0))
                                        .child(scale("scale-115", "115%", 1.15))
                                        .child(scale("scale-130", "130%", 1.30)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .pt(px(10.))
                                .pb(px(4.))
                                .child(
                                    div()
                                        .px(px(8.))
                                        .pb(px(4.))
                                        .child(label(crate::i18n::t("PAINÉIS"), "")),
                                )
                                .child(toggle(
                                    "pref-auto-collapse",
                                    crate::i18n::t("Recolher inspetor automaticamente"),
                                    crate::i18n::t("Esconde-o quando nada está selecionado"),
                                    auto_hide,
                                    Box::new(ToggleAutoCollapseInspector),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(crate::constants::UPDATE_PREF_SECTION_GAP_PX))
                                .pt(px(crate::constants::UPDATE_PREF_SECTION_PT_PX))
                                .pb(px(crate::constants::UPDATE_PREF_SECTION_PB_PX))
                                .child(
                                    div()
                                        .px(px(crate::constants::UPDATE_PREF_HEADER_PAD_X_PX))
                                        .pb(px(crate::constants::UPDATE_PREF_HEADER_PB_PX))
                                        .child(label(crate::i18n::t("ATUALIZAÇÕES"), "")),
                                )
                                .child(toggle(
                                    crate::constants::ID_PREF_AUTO_UPDATE,
                                    crate::i18n::t("Atualizar automaticamente"),
                                    crate::i18n::t(
                                        "Baixa e instala novas versões em segundo plano",
                                    ),
                                    auto_update,
                                    Box::new(ToggleAutoUpdate),
                                ))
                                // desativada por razão do ambiente: o texto e o link das Releases
                                // no lugar da ação (nenhum polling)
                                .children(update_note.clone().map(|note| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(crate::constants::UPDATE_PREF_NOTE_GAP_PX))
                                        .px(px(crate::constants::UPDATE_PREF_NOTE_PAD_X_PX))
                                        .child(
                                            div()
                                                .text_size(px(
                                                    crate::constants::UPDATE_PREF_NOTE_FONT_PX,
                                                ))
                                                .text_color(g.text_faint)
                                                .child(note),
                                        )
                                        .child(
                                            div()
                                                .id(crate::constants::ID_PREF_UPDATE_RELEASES)
                                                .role(Role::Link)
                                                .aria_label(crate::i18n::t("Ver Releases"))
                                                .focusable()
                                                .tab_stop(true)
                                                .cursor_pointer()
                                                .text_size(px(
                                                    crate::constants::UPDATE_PREF_NOTE_FONT_PX,
                                                ))
                                                .text_color(g.accent)
                                                .on_click(|_, _, cx| {
                                                    cx.open_url(crate::constants::RELEASES_URL);
                                                })
                                                .child(crate::i18n::t("Ver Releases")),
                                        )
                                })),
                        ),
                )
            })
    }
}
