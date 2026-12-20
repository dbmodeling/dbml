//! Moldura e peças comuns dos diálogos e da paleta (botões, atalhos, segmentados, ícones).

use super::*;

/// Moldura comum dos diálogos: fundo `modal` opaco, borda `edge_strong`, raio 14, título 13px
/// semibold. (A sombra é fixa no `gpui-component`.)
pub(super) fn dialog_frame(
    d: Dialog,
    g: &Glass,
    width: f32,
    title: Option<&'static str>,
) -> Dialog {
    let d = d
        .entrance(gpui_kit::component::dialog::DialogEntrance::FadeSlide)
        .w(px(width))
        .bg(g.modal.alpha(1.))
        .border_color(g.edge_strong)
        .rounded(px(14.));
    match title {
        Some(t) => d.title(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t),
        ),
        None => d,
    }
}

/// Diálogo do v4: sem padding nem botão de fechar da moldura (o conteúdo traz o cabeçalho).
pub(super) fn dialog_bare(d: Dialog, g: &Glass, width: f32) -> Dialog {
    dialog_frame(d, g, width, None)
        .close_button(false)
        .p(px(0.))
        .overflow_hidden()
}

/// Botão X do cabeçalho dos diálogos (Esc também fecha).
pub(super) fn dialog_close(g: &Glass) -> Stateful<Div> {
    let (h, t) = (g.hover, g.text);
    div()
        .id("dialog-close")
        .role(Role::Button)
        .aria_label(crate::i18n::t("Fechar"))
        .flex_none()
        .p(px(6.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(g.text_faint)
        .hover(move |s| s.bg(h).text_color(t))
        .on_click(|_, window, cx| window.close_dialog(cx))
        .child(Icon::new(IconName::X).size(px(15.)))
}

/// Cabeçalho dos diálogos: título 15px semibold, subtítulo 12.5px e X à direita.
pub(super) fn dialog_header(
    g: &Glass,
    title: impl Into<SharedString>,
    subtitle: &'static str,
) -> Div {
    let title: SharedString = title.into();
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .pl(px(18.))
        .pr(px(12.))
        .pt(px(16.))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(g.text_muted)
                        .child(subtitle),
                ),
        )
        .child(dialog_close(g))
}

/// Botão de rodapé dos diálogos: `primary` = acento, `outline` = contorno, senão texto.
pub(super) fn dialog_btn(
    g: &Glass,
    id: &'static str,
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    primary: bool,
    outline: bool,
    enabled: bool,
) -> Stateful<Div> {
    let (hover, text) = (g.hover, g.text);
    div()
        .id(id)
        .role(Role::Button)
        .h(px(32.))
        .px(px(14.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(TEXT_SM)
        .when(primary, |d| {
            d.bg(g.accent)
                .text_color(gpui_kit::white())
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!primary, |d| d.text_color(g.text_muted))
        .when(outline, |d| d.border_1().border_color(g.edge_strong))
        .when(enabled, |d| {
            d.cursor_pointer()
                .when(!primary, |d| d.hover(move |s| s.bg(hover).text_color(text)))
        })
        .when(!enabled, |d| d.opacity(0.5))
        .children(icon.map(|i| Icon::new(i).size(px(13.))))
        .child(label.into())
}

/// Ícone da linha da paleta, por grupo do catálogo.
pub(super) fn group_icon(group: &str) -> IconName {
    match group {
        "Arquivo" => IconName::File,
        "Editar" => IconName::Pencil,
        "Exibir" => IconName::PanelsTopLeft,
        "Canvas" => IconName::Frame,
        "Tabelas" => IconName::Table2,
        "Aparência" => IconName::Palette,
        "Editor" => IconName::Braces,
        actions::GROUP_EXPORT_CODE => IconName::Database,
        actions::GROUP_EXPORT_IMAGE => IconName::Image,
        _ => IconName::Command,
    }
}

/// Ícone específico de cada ação (para a paleta de comandos e os submenus do menu principal).
pub(super) fn action_icon(action: &dyn Action, group: &str) -> IconName {
    if action.partial_eq(&NewFile) {
        IconName::FilePlus
    } else if action.partial_eq(&OpenFile) {
        IconName::FolderOpen
    } else if action.partial_eq(&OpenFolder) {
        IconName::FolderTree
    } else if action.partial_eq(&CloseTab) {
        IconName::X
    } else if action.partial_eq(&SaveFile) {
        IconName::Save
    } else if action.partial_eq(&ImportSqlDdl) {
        IconName::FileInput
    } else if action.partial_eq(&ConnectDatabase)
        || action.partial_eq(&CompareDatabase)
        || action.partial_eq(&GenerateMigration)
    {
        IconName::Database
    } else if action.partial_eq(&Quit) {
        IconName::LogOut
    } else if action.partial_eq(&Undo) {
        IconName::Undo2
    } else if action.partial_eq(&Redo) {
        IconName::Redo2
    } else if action.partial_eq(&NextTab) {
        IconName::ArrowRight
    } else if action.partial_eq(&PrevTab) {
        IconName::ArrowLeft
    } else if action.partial_eq(&CheckForUpdates) {
        IconName::RefreshCw
    } else if action.partial_eq(&RestartToUpdate) {
        IconName::RotateCw
    } else if action.partial_eq(&InstallReadyUpdate) || action.partial_eq(&ToggleAutoUpdate) {
        IconName::ArrowDown
    } else if action.partial_eq(&ShowFiles) {
        IconName::Folder
    } else if action.partial_eq(&ShowSchema) {
        IconName::Table2
    } else if action.partial_eq(&ShowProblems) || action.partial_eq(&ReportIssue) {
        IconName::TriangleAlert
    } else if action.partial_eq(&ToggleTheme) {
        IconName::SunMoon
    } else if action.partial_eq(&ThemeLight) {
        IconName::Sun
    } else if action.partial_eq(&ThemeDark) {
        IconName::Moon
    } else if action.partial_eq(&ToggleEditor) || action.partial_eq(&ShowCodeView) {
        IconName::Braces
    } else if action.partial_eq(&ShowDiagramView) {
        IconName::Workflow
    } else if action.partial_eq(&ShowSplitView) {
        IconName::Columns2
    } else if action.partial_eq(&FilterExplorer) {
        IconName::ListFilter
    } else if action.partial_eq(&ToggleSidebar) {
        IconName::PanelLeft
    } else if action.partial_eq(&ToggleInspector) || action.partial_eq(&ToggleAutoCollapseInspector)
    {
        IconName::PanelRight
    } else if action.partial_eq(&ToggleLegend) {
        IconName::Info
    } else if action.partial_eq(&ToolSelect) {
        IconName::MousePointer2
    } else if action.partial_eq(&ToolHand) {
        IconName::Hand
    } else if action.partial_eq(&FitView) {
        IconName::Scan
    } else if action.partial_eq(&Relayout) {
        IconName::LayoutGrid
    } else if action.partial_eq(&ZoomIn) {
        IconName::ZoomIn
    } else if action.partial_eq(&ZoomOut) {
        IconName::ZoomOut
    } else if action.partial_eq(&Deselect) {
        IconName::SquareDashed
    } else if action.partial_eq(&NewTable) {
        IconName::SquarePlus
    } else if action.partial_eq(&NewEnum) {
        IconName::List
    } else if action.partial_eq(&DeleteSelection) {
        IconName::Trash
    } else if action.partial_eq(&RenameSelected) || action.partial_eq(&EditTableNote) {
        IconName::Pencil
    } else if action.partial_eq(&CutTables) {
        IconName::Scissors
    } else if action.partial_eq(&PasteTables) {
        IconName::ClipboardPaste
    } else if action.partial_eq(&SelectAllTables) {
        IconName::SquareDashed
    } else if action.partial_eq(&CycleDetail) || action.partial_eq(&CycleAllDetail) {
        IconName::ChevronsUpDown
    } else if action.partial_eq(&DuplicateTable) || action.partial_eq(&CopyTables) {
        IconName::Copy
    } else if action.partial_eq(&RevealInDbml) {
        IconName::FileCode
    } else if action.partial_eq(&GroupSelection) || action.partial_eq(&UngroupSelection) {
        IconName::Group
    } else if action.partial_eq(&FormatDocument) {
        IconName::WandSparkles
    } else if action.partial_eq(&ExportMermaid) {
        IconName::GitFork
    } else if action.partial_eq(&ExportSvg) {
        IconName::PenTool
    } else if action.partial_eq(&AddPresetUuidPk) {
        IconName::FingerprintPattern
    } else if action.partial_eq(&AddPresetBigIntPk) {
        IconName::KeyRound
    } else if action.partial_eq(&AddPresetTimestamps) {
        IconName::Clock
    } else if action.partial_eq(&AddPresetSoftDelete) {
        IconName::Archive
    } else if action.partial_eq(&ShowShortcuts) {
        IconName::Keyboard
    } else if action.partial_eq(&ShowTour) {
        IconName::Info
    } else if action.partial_eq(&ShowWhatsNew) {
        IconName::WandSparkles
    } else {
        group_icon(group)
    }
}

/// Atalho à direita: mono 10.5px, `text_muted`, chip com fundo `input`, borda `edge_strong` e raio 5.
pub(super) fn shortcut_chip(k: Kbd, g: &Glass) -> Kbd {
    k.font_family(FONT_MONO)
        .text_size(px(10.5))
        .text_color(g.text_muted)
        .bg(g.input)
        .border_1()
        .border_color(g.edge_strong)
        .rounded(px(5.))
}

/// Seletor segmentado do v4 (trilho `g.input`, ativo em acento) no lugar de uma fileira de botões.
/// `items`: (id, rótulo, ativo, habilitado); `pick` recebe o índice clicado.
pub(super) fn segmented(
    g: &Glass,
    items: &[(&'static str, &'static str, bool, bool)],
    pick: impl Fn(usize, &mut App) + 'static,
) -> Div {
    let pick = std::rc::Rc::new(pick);
    let text = g.text;
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(9.))
        .bg(g.input);
    for (i, &(id, label, on, enabled)) in items.iter().enumerate() {
        let pick = pick.clone();
        row = row.child(
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .h(px(26.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .text_size(px(12.5))
                .text_color(if on {
                    gpui_kit::white()
                } else if enabled {
                    g.text_muted
                } else {
                    g.text_faint
                })
                .when(on, |d| d.bg(g.accent))
                .when(enabled && !on, |d| d.hover(move |s| s.text_color(text)))
                .when(enabled, |d| {
                    d.cursor_pointer().on_click(move |_, _, cx| pick(i, cx))
                })
                .child(label),
        );
    }
    row
}
