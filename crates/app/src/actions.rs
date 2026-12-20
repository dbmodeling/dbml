//! Ações do app. Toda ação tem atalho e aparece na paleta de comandos e nos menus.

use gpui_kit::*;

actions!(
    app,
    [
        NewFile,
        OpenFile,
        OpenFolder,
        CloseTab,
        NextTab,
        PrevTab,
        ShowFiles,
        ShowSchema,
        ShowProblems,
        ShowConnections,
        ConnectToSaved,
        SaveCurrentConnection,
        ReimportFromSaved,
        CompareDriftWithSaved,
        NewConnectionGroup,
        FocusConnectionsSearch,
        SaveConnectionInDialog,
        SaveConnectionAsNewInDialog,
        ConnectInDialog,
        SaveFile,
        Undo,
        Redo,
        Quit,
        OpenPalette,
        QuickSearch,
        ShowShortcuts,
        ShowTour,
        ShowWhatsNew,
        OpenSample,
        ReportIssue,
        ToggleTheme,
        ThemeLight,
        ThemeDark,
        ToggleEditor,
        ShowDiagramView,
        ShowSplitView,
        ShowCodeView,
        FilterExplorer,
        ToggleSidebar,
        ToggleInspector,
        ToggleAgentPanel,
        AuthenticateAcpAgent,
        StopAcpAgent,
        ToggleCollabPopover,
        CollabHostP2pRoom,
        CollabToggleP2p,
        CollabForceRelay,
        CollabInviteDirect,
        CollabAcceptAnswer,
        CollabJoinRoom,
        ToggleLegend,
        ToggleMinimap,
        ToggleLineage,
        ToggleSqlRecords,
        FitView,
        Relayout,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        ToolSelect,
        ToolHand,
        Deselect,
        LangPortuguese,
        LangEnglish,
        GroupSelection,
        NewTable,
        NewEnum,
        DuplicateTable,
        RevealInDbml,
        EditTableNote,
        DeleteSelection,
        RenameSelected,
        ResetPanels,
        UngroupSelection,
        FormatDocument,
        MoveLineUp,
        MoveLineDown,
        ZoomInUi,
        ZoomOutUi,
        ResetUiZoom,
        ToggleAutoCollapseInspector,
        ExportSqlPostgres,
        ExportSqlMysql,
        ExportSqlSqlite,
        ExportSqlSqlServer,
        ExportSqlOracle,
        ExportMermaid,
        ExportDocsHtml,
        ExportDocsMarkdown,
        ExportPng,
        ExportJpeg,
        ExportSvg,
        ImportSqlDdl,
        ConnectDatabase,
        AddPresetUuidPk,
        AddPresetBigIntPk,
        AddPresetTimestamps,
        AddPresetSoftDelete,
        ToggleEdgeStraight,
        ResetEdgeCurve,
        ToggleFocusMode,
        CycleFocusDepth,
        ToggleDiffMode,
        NextDiffChange,
        PrevDiffChange,
        CompareDatabase,
        GenerateMigration,
        CopyMigration,
        SaveMigration,
        BringDiffChange,
        BringAllDiffChanges,
        TogglePasswordVisibility,
        CheckForUpdates,
        RestartToUpdate,
        InstallReadyUpdate,
        ToggleAutoUpdate,
        CopyTables,
        CutTables,
        PasteTables,
        SelectAllTables,
        CycleDetail,
        CycleAllDetail,
        ToggleGridSnap,
        ToggleGroupCollapse,
        CollapseAllGroups,
        ExpandAllGroups,
        OpenContextMenu,
        ToggleToolsCollapsed,
        ResetBarsLayout,
        CancelToolsDrag,
    ]
);

/// Põe o rail (e o painel lateral) de um lado da janela; o inspector vai para o oposto.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = app, no_json)]
pub struct MoveRail(pub crate::bars::RailSide);

/// Encaixa a ilha de ferramentas numa borda do canvas.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = app, no_json)]
pub struct MoveTools(pub crate::bars::ToolsDock);

/// Mostra ou oculta um botão do rail.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = app, no_json)]
pub struct ToggleRailButton(pub crate::bars::RailButton);

/// Comandos de paleta do lado do rail, na ordem do menu.
pub const RAIL_SIDE_COMMANDS: [(crate::bars::RailSide, &str); 2] = [
    (crate::bars::RailSide::Left, "Rail: mover para a esquerda"),
    (crate::bars::RailSide::Right, "Rail: mover para a direita"),
];
/// Comandos de paleta da borda da ilha de ferramentas, na ordem do menu.
pub const TOOLS_DOCK_COMMANDS: [(crate::bars::ToolsDock, &str); 4] = [
    (
        crate::bars::ToolsDock::Left,
        "Ferramentas: mover para a esquerda",
    ),
    (
        crate::bars::ToolsDock::Right,
        "Ferramentas: mover para a direita",
    ),
    (
        crate::bars::ToolsDock::Top,
        "Ferramentas: mover para o topo",
    ),
    (
        crate::bars::ToolsDock::Bottom,
        "Ferramentas: mover para a base",
    ),
];
pub const CMD_TOGGLE_TOOLS_COLLAPSED: &str = "Ferramentas: recolher/expandir";
pub const CMD_RESET_BARS_LAYOUT: &str = "Layout: restaurar padrão";

/// Ação de disposição das barras? Elas ficam no submenu Exibir → Aparência, não soltas em Exibir.
pub fn is_bars_action(action: &dyn Action) -> bool {
    let any = action.as_any();
    any.is::<MoveRail>()
        || any.is::<MoveTools>()
        || any.is::<ToggleRailButton>()
        || any.is::<ToggleToolsCollapsed>()
        || any.is::<ResetBarsLayout>()
}

/// Atalhos da alça da ilha focada: `Shift+Setas` trocam a borda, `Enter` recolhe/expande e
/// `Esc` cancela o arrasto. Ficam fora do catálogo (a paleta já tem os comandos equivalentes).
pub fn tools_grip_bindings() -> Vec<KeyBinding> {
    let ctx = Some(crate::constants::TOOLS_GRIP_CTX);
    let mut out: Vec<KeyBinding> = crate::bars::ToolsDock::ALL
        .into_iter()
        .map(|dock| {
            let key = match dock {
                crate::bars::ToolsDock::Left => "shift-left",
                crate::bars::ToolsDock::Right => "shift-right",
                crate::bars::ToolsDock::Top => "shift-up",
                crate::bars::ToolsDock::Bottom => "shift-down",
            };
            KeyBinding::new(key, MoveTools(dock), ctx)
        })
        .collect();
    out.push(KeyBinding::new("enter", ToggleToolsCollapsed, ctx));
    out.push(KeyBinding::new("escape", CancelToolsDrag, ctx));
    out
}

/// Alinha ou distribui as tabelas selecionadas.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = app, no_json)]
pub struct ArrangeTables(pub layout::Arrange);

/// Ações de alinhar/distribuir e seus rótulos, na ordem da paleta e do menu de contexto.
pub const ARRANGE_LABELS: [(layout::Arrange, &str); 8] = [
    (layout::Arrange::Left, "Alinhar à esquerda"),
    (layout::Arrange::CenterX, "Centralizar na horizontal"),
    (layout::Arrange::Right, "Alinhar à direita"),
    (layout::Arrange::Top, "Alinhar ao topo"),
    (layout::Arrange::CenterY, "Centralizar na vertical"),
    (layout::Arrange::Bottom, "Alinhar à base"),
    (layout::Arrange::DistributeX, "Distribuir na horizontal"),
    (layout::Arrange::DistributeY, "Distribuir na vertical"),
];

/// Grupo do catálogo das ações do modal "Conectar ao banco".
pub const GROUP_CONNECTION: &str = "Conexão";

/// Grupo do catálogo: comandos de colaboração P2P.
pub use crate::constants::GROUP_COLLAB;

/// Grupo do catálogo / dropdown da barra: exportação de código (SQL por banco, Mermaid).
pub const GROUP_EXPORT_CODE: &str = "Exportar código";
/// Grupo do catálogo / dropdown da barra: exportação de imagem (PNG, JPEG, SVG).
pub const GROUP_EXPORT_IMAGE: &str = "Exportar imagem";

/// Contexto de teclado do shell (atalhos com modificador valem na janela toda).
pub const CTX: &str = "Shell";
/// Contexto do canvas focado: atalhos de uma tecla só valem aqui, para não
/// disparar enquanto se digita no editor.
pub const CANVAS: &str = "Canvas";
/// Contexto do modal "Conectar ao banco": suas ações só existem (atalho e paleta) com ele aberto.
pub const CONNECT_DB: &str = "ConnectDb";
/// Contexto do painel Conexões: busca local e atalhos específicos do painel.
pub const CONNECTIONS_PANEL: &str = crate::constants::CTX_CONNECTIONS_PANEL;

/// O que o auto-update oferece agora, para a paleta listar só o que dá para fazer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UpdateOffers {
    /// Há versão instalada aguardando o reinício ("Reiniciar para atualizar").
    pub restart: bool,
    /// Há versão baixada e verificada esperando o clique ("Instalar atualização").
    pub install: bool,
}

/// A paleta lista a ação? As do modal de conexão só enquanto ele está aberto; "Reiniciar para
/// atualizar" só quando há versão instalada aguardando o reinício; "Instalar atualização" só com
/// uma versão pronta para instalar.
#[must_use]
pub fn palette_lists(entry: &Entry, connect_dialog_open: bool, offers: UpdateOffers) -> bool {
    if entry.action.partial_eq(&RestartToUpdate) {
        return offers.restart;
    }
    if entry.action.partial_eq(&InstallReadyUpdate) {
        return offers.install;
    }
    entry.context != CONNECT_DB || connect_dialog_open
}

pub struct Entry {
    pub action: Box<dyn Action>,
    pub group: &'static str,
    pub label: &'static str,
    pub context: &'static str,
    pub binding: Option<KeyBinding>,
}

/// Fonte única para keybindings, paleta de comandos, menus e diálogo de atalhos.
#[expect(
    clippy::too_many_lines,
    reason = "declarative action catalog table; kept flat as single source of truth"
)]
pub fn catalog() -> Vec<Entry> {
    fn e<A: Action + Clone>(
        key: &'static str,
        action: A,
        group: &'static str,
        label: &'static str,
    ) -> Entry {
        // atalhos sem Ctrl só valem com o canvas focado (não disparam ao digitar no editor)
        let context =
            if key.starts_with("ctrl") || key.starts_with("alt") || key.starts_with("secondary") {
                CTX
            } else {
                CANVAS
            };
        entry(context, key, action, group, label)
    }
    /// Atalho que só vale com o canvas focado, mesmo com Ctrl: no editor e nos campos de texto a
    /// tecla continua sendo deles.
    fn canvas<A: Action + Clone>(
        key: &'static str,
        action: A,
        group: &'static str,
        label: &'static str,
    ) -> Entry {
        entry(CANVAS, key, action, group, label)
    }
    fn entry<A: Action + Clone>(
        context: &'static str,
        key: &'static str,
        action: A,
        group: &'static str,
        label: &'static str,
    ) -> Entry {
        Entry {
            binding: (!key.is_empty()).then(|| KeyBinding::new(key, action.clone(), Some(context))),
            action: Box::new(action),
            group,
            label: crate::i18n::t(label),
            context,
        }
    }
    let toggle_password = Entry {
        binding: Some(KeyBinding::new(
            "ctrl-shift-h",
            TogglePasswordVisibility,
            Some(CONNECT_DB),
        )),
        action: Box::new(TogglePasswordVisibility),
        group: GROUP_CONNECTION,
        label: crate::i18n::t("Mostrar/ocultar senha"),
        context: CONNECT_DB,
    };
    let mut entries = vec![
        e("ctrl-n", NewFile, "Arquivo", "Novo arquivo"),
        e("ctrl-o", OpenFile, "Arquivo", "Abrir arquivo .dbml…"),
        e(
            "ctrl-shift-o",
            OpenFolder,
            "Arquivo",
            "Abrir pasta do projeto…",
        ),
        e("ctrl-w", CloseTab, "Arquivo", "Fechar aba"),
        e("ctrl-tab", NextTab, "Exibir", "Próxima aba"),
        e("ctrl-shift-tab", PrevTab, "Exibir", "Aba anterior"),
        e(
            "ctrl-shift-e",
            ShowFiles,
            "Exibir",
            "Mostrar arquivos do projeto",
        ),
        e(
            "ctrl-shift-d",
            ShowSchema,
            "Exibir",
            "Mostrar esquema (tabelas)",
        ),
        e("ctrl-shift-m", ShowProblems, "Exibir", "Mostrar problemas"),
        e(
            "secondary-shift-k",
            ShowConnections,
            "Exibir",
            "Mostrar conexões salvas",
        ),
        e("ctrl-s", SaveFile, "Arquivo", "Salvar"),
        e("ctrl-z", Undo, "Editar", "Desfazer"),
        e("ctrl-shift-z", Redo, "Editar", "Refazer"),
        e("ctrl-q", Quit, "Arquivo", "Sair"),
        e(
            "ctrl-t",
            ToggleTheme,
            "Exibir",
            "Alternar tema claro/escuro",
        ),
        e("ctrl-e", ToggleEditor, "Exibir", "Alternar editor DBML"),
        e("ctrl-1", ShowDiagramView, "Exibir", "Visão Diagrama"),
        e("ctrl-2", ShowSplitView, "Exibir", "Visão Dividido · DBML"),
        e(
            "ctrl-alt-e",
            ShowCodeView,
            "Exibir",
            "Visão de código (somente editor)",
        ),
        e(
            "ctrl-shift-f",
            FilterExplorer,
            "Exibir",
            "Alternar filtro do esquema",
        ),
        e("ctrl-b", ToggleSidebar, "Exibir", "Alternar painel lateral"),
        e("ctrl-i", ToggleInspector, "Exibir", "Alternar inspector"),
        e(
            "ctrl-shift-a",
            ToggleAgentPanel,
            "Exibir",
            "Alternar agente ACP",
        ),
        e("", AuthenticateAcpAgent, "Exibir", "Autenticar agente ACP"),
        e("", StopAcpAgent, "Exibir", "Parar agente ACP"),
        e("ctrl-shift-l", ToggleLegend, "Exibir", "Alternar legenda"),
        e("m", ToggleMinimap, "Canvas", "Alternar minimapa"),
        e("", ToggleLineage, "Canvas", "Mostrar/ocultar linhagem"),
        e(
            "ctrl-alt-0",
            ResetPanels,
            "Exibir",
            "Restaurar largura dos painéis",
        ),
        e("v", ToolSelect, "Canvas", "Ferramenta Selecionar"),
        e("h", ToolHand, "Canvas", "Ferramenta Mão (mover a vista)"),
        e("shift-1", FitView, "Canvas", "Ajustar à tela"),
        e("ctrl-l", Relayout, "Canvas", "Auto-layout"),
        e("ctrl-=", ZoomIn, "Canvas", "Aumentar zoom"),
        e("ctrl--", ZoomOut, "Canvas", "Diminuir zoom"),
        e("shift-0", ResetZoom, "Canvas", "Restaurar zoom (100%)"),
        e("escape", Deselect, "Canvas", "Limpar seleção"),
        e("", ToggleEdgeStraight, "Canvas", "Relação: reta/curva"),
        e(
            "",
            ResetEdgeCurve,
            "Canvas",
            "Relação: restaurar curva automática",
        ),
        e("t", NewTable, "Tabelas", "Nova tabela"),
        e("e", NewEnum, "Tabelas", "Novo enum"),
        e(
            "delete",
            DeleteSelection,
            "Tabelas",
            "Excluir tabelas selecionadas",
        ),
        e("f2", RenameSelected, "Tabelas", "Renomear tabela"),
        canvas("ctrl-c", CopyTables, "Tabelas", "Copiar tabelas"),
        canvas("ctrl-x", CutTables, "Tabelas", "Recortar tabelas"),
        canvas("ctrl-v", PasteTables, "Tabelas", "Colar tabelas"),
        canvas(
            "ctrl-d",
            DuplicateTable,
            "Tabelas",
            "Duplicar tabelas selecionadas",
        ),
        canvas(
            "ctrl-a",
            SelectAllTables,
            "Tabelas",
            "Selecionar todas as tabelas",
        ),
        e("c", CycleDetail, "Canvas", "Alternar detalhe do cartão"),
        e(
            "",
            CycleAllDetail,
            "Canvas",
            "Alternar detalhe de todas as tabelas",
        ),
        e("", ToggleGridSnap, "Canvas", "Alinhar à grade"),
        // `Shift+K` (sem Ctrl): `secondary-shift-k` é "Mostrar conexões salvas"
        canvas(
            "shift-k",
            ToggleGroupCollapse,
            "Canvas",
            crate::constants::CMD_GROUP_TOGGLE_COLLAPSE,
        ),
        canvas(
            "",
            CollapseAllGroups,
            "Canvas",
            crate::constants::CMD_GROUPS_COLLAPSE_ALL,
        ),
        canvas(
            "",
            ExpandAllGroups,
            "Canvas",
            crate::constants::CMD_GROUPS_EXPAND_ALL,
        ),
        e(
            "shift-f10",
            OpenContextMenu,
            "Canvas",
            "Abrir menu de contexto",
        ),
        e("ctrl-alt-d", RevealInDbml, "Exibir", "Ver tabela no DBML"),
        e(
            "ctrl-alt-n",
            EditTableNote,
            "Tabelas",
            "Editar nota da tabela",
        ),
        e(
            "ctrl-g",
            GroupSelection,
            "Tabelas",
            "Agrupar tabelas selecionadas",
        ),
        e(
            "ctrl-shift-g",
            UngroupSelection,
            "Tabelas",
            "Desagrupar tabela",
        ),
        e("", ThemeLight, "Aparência", "Tema: Claro"),
        e("", ThemeDark, "Aparência", "Tema: Escuro"),
        e(
            "",
            LangPortuguese,
            "Aparência",
            "Idioma: Português (Brasil)",
        ),
        e("", LangEnglish, "Aparência", "Language: English"),
        e(
            "ctrl-shift-=",
            ZoomInUi,
            "Aparência",
            "Aumentar escala da interface (fontes e ícones)",
        ),
        e(
            "ctrl-shift--",
            ZoomOutUi,
            "Aparência",
            "Diminuir escala da interface (fontes e ícones)",
        ),
        e(
            "ctrl-shift-0",
            ResetUiZoom,
            "Aparência",
            "Redefinir escala da interface",
        ),
        e(
            "ctrl-shift-i",
            ToggleAutoCollapseInspector,
            "Exibir",
            "Recolher inspetor automaticamente sem seleção",
        ),
        e(
            "alt-shift-f",
            FormatDocument,
            "Editor",
            "Formatar documento",
        ),
        e("alt-up", MoveLineUp, "Editor", "Mover linha para cima"),
        e("alt-down", MoveLineDown, "Editor", "Mover linha para baixo"),
        e("ctrl-k", OpenPalette, "Ajuda", "Paleta de comandos"),
        e(
            "ctrl-f",
            QuickSearch,
            "Exibir",
            "Busca rápida (tabelas, colunas, enums)",
        ),
        e("f", ToggleFocusMode, "Canvas", "Modo Foco (vizinhança FK)"),
        e(
            "shift-f",
            CycleFocusDepth,
            "Canvas",
            "Modo Foco: alternar 1-hop / 2-hop",
        ),
        e(
            "ctrl-alt-g",
            ToggleDiffMode,
            "Exibir",
            "Comparar com HEAD (git)",
        ),
        e("n", NextDiffChange, "Canvas", "Comparar: próxima mudança"),
        e(
            "shift-n",
            PrevDiffChange,
            "Canvas",
            "Comparar: mudança anterior",
        ),
        e(
            "",
            CompareDatabase,
            "Exibir",
            "Comparar com banco de dados…",
        ),
        e(
            "",
            GenerateMigration,
            "Exibir",
            "Gerar migração SQL a partir da comparação",
        ),
        e("", CopyMigration, "Exibir", "Migração: copiar o script"),
        e(
            "",
            SaveMigration,
            "Exibir",
            "Migração: salvar o script .sql",
        ),
        e(
            "b",
            BringDiffChange,
            "Canvas",
            "Comparar: trazer o item em foco do banco para o modelo",
        ),
        e(
            "",
            BringAllDiffChanges,
            "Canvas",
            "Comparar: trazer tudo do banco para o modelo",
        ),
        e("ctrl-/", ShowShortcuts, "Ajuda", "Atalhos de teclado"),
        e("", ShowTour, "Ajuda", "Tour guiado"),
        e("", ShowWhatsNew, "Ajuda", "O que há de novo"),
        e("", OpenSample, "Ajuda", "Ver exemplo"),
        e("", ReportIssue, "Ajuda", "Reportar problema"),
        // Sem atalho próprio (como Tour e Novidades): todas as três ficam na paleta (Ctrl+K) e no
        // menu do projeto; "Reiniciar" aparece na paleta e na title bar só com versão pendente.
        e("", CheckForUpdates, "Ajuda", "Verificar atualizações"),
        e("", RestartToUpdate, "Ajuda", crate::updater_ui::KEY_RESTART),
        e(
            "",
            InstallReadyUpdate,
            "Ajuda",
            crate::updater_ui::KEY_INSTALL_READY_COMMAND,
        ),
        e(
            "",
            ToggleAutoUpdate,
            "Ajuda",
            "Alternar atualização automática",
        ),
        e(
            "",
            ExportSqlPostgres,
            GROUP_EXPORT_CODE,
            "Exportar código: PostgreSQL (.sql)",
        ),
        e(
            "",
            ExportSqlMysql,
            GROUP_EXPORT_CODE,
            "Exportar código: MySQL (.sql)",
        ),
        e(
            "",
            ExportSqlSqlite,
            GROUP_EXPORT_CODE,
            "Exportar código: SQLite (.sql)",
        ),
        e(
            "",
            ExportSqlSqlServer,
            GROUP_EXPORT_CODE,
            "Exportar código: SQL Server (.sql)",
        ),
        e(
            "",
            ExportSqlOracle,
            GROUP_EXPORT_CODE,
            "Exportar código: Oracle (.sql)",
        ),
        e(
            "",
            ToggleSqlRecords,
            "Arquivo",
            "Exportar SQL: incluir dados de exemplo",
        ),
        e(
            "",
            ExportMermaid,
            GROUP_EXPORT_CODE,
            "Exportar código: Mermaid erDiagram (.mmd)",
        ),
        e(
            "",
            ExportDocsHtml,
            GROUP_EXPORT_CODE,
            "Exportar documentação: HTML (.html)",
        ),
        e(
            "",
            ExportDocsMarkdown,
            GROUP_EXPORT_CODE,
            "Exportar documentação: Markdown (.md)",
        ),
        e("", ExportPng, GROUP_EXPORT_IMAGE, "Exportar imagem: PNG"),
        e("", ExportJpeg, GROUP_EXPORT_IMAGE, "Exportar imagem: JPEG"),
        e(
            "",
            ExportSvg,
            GROUP_EXPORT_IMAGE,
            "Exportar imagem: SVG vetorial",
        ),
        // Colaboração P2P: só paleta (sem atalho, como Tour e Novidades); abrem o popover da sala
        // e atuam inline, sem modal.
        e(
            "",
            CollabHostP2pRoom,
            GROUP_COLLAB,
            crate::constants::CMD_COLLAB_HOST_P2P,
        ),
        e(
            "",
            CollabToggleP2p,
            GROUP_COLLAB,
            crate::constants::CMD_COLLAB_TOGGLE_P2P,
        ),
        e(
            "",
            CollabForceRelay,
            GROUP_COLLAB,
            crate::constants::CMD_COLLAB_FORCE_RELAY,
        ),
        e(
            "",
            CollabInviteDirect,
            GROUP_COLLAB,
            crate::constants::CMD_COLLAB_INVITE_DIRECT,
        ),
        e(
            "",
            CollabAcceptAnswer,
            GROUP_COLLAB,
            crate::constants::CMD_COLLAB_ACCEPT_ANSWER,
        ),
        e(
            "",
            CollabJoinRoom,
            GROUP_COLLAB,
            crate::constants::CMD_COLLAB_JOIN_ROOM,
        ),
        e("ctrl-alt-i", ImportSqlDdl, "Arquivo", "Importar SQL DDL…"),
        e(
            "ctrl-alt-c",
            ConnectDatabase,
            "Arquivo",
            "Conectar ao banco…",
        ),
        e("", ConnectToSaved, GROUP_CONNECTION, "Conectar a…"),
        e(
            "",
            SaveCurrentConnection,
            GROUP_CONNECTION,
            "Salvar conexão atual",
        ),
        e(
            "",
            ReimportFromSaved,
            GROUP_CONNECTION,
            "Reimportar da conexão salva",
        ),
        e(
            "",
            CompareDriftWithSaved,
            GROUP_CONNECTION,
            "Comparar drift com conexão salva",
        ),
        e(
            "",
            NewConnectionGroup,
            GROUP_CONNECTION,
            "Novo grupo de conexões…",
        ),
        entry(
            CONNECTIONS_PANEL,
            "secondary-f",
            FocusConnectionsSearch,
            GROUP_CONNECTION,
            "Buscar conexões",
        ),
        entry(
            CONNECT_DB,
            "secondary-s",
            SaveConnectionInDialog,
            GROUP_CONNECTION,
            "Salvar conexão",
        ),
        entry(
            CONNECT_DB,
            "secondary-shift-s",
            SaveConnectionAsNewInDialog,
            GROUP_CONNECTION,
            "Salvar como nova",
        ),
        entry(
            CONNECT_DB,
            "secondary-enter",
            ConnectInDialog,
            GROUP_CONNECTION,
            "Conectar no diálogo",
        ),
        e(
            "",
            AddPresetUuidPk,
            "Editar",
            "Adicionar predefinição de coluna: UUID PK",
        ),
        e(
            "",
            AddPresetBigIntPk,
            "Editar",
            "Adicionar predefinição de coluna: BigInt PK",
        ),
        e(
            "",
            AddPresetTimestamps,
            "Editar",
            "Adicionar predefinição de coluna: Timestamps",
        ),
        e(
            "",
            AddPresetSoftDelete,
            "Editar",
            "Adicionar predefinição de coluna: Soft Delete",
        ),
        toggle_password,
    ];
    entries.extend(
        ARRANGE_LABELS
            .iter()
            .map(|&(how, label)| e("", ArrangeTables(how), "Canvas", label)),
    );
    // disposição das barras: só paleta e submenu Exibir → Aparência (sem atalho global)
    let view = crate::constants::GROUP_VIEW;
    entries.extend(
        RAIL_SIDE_COMMANDS
            .iter()
            .map(|&(side, label)| e("", MoveRail(side), view, label)),
    );
    entries.extend(
        TOOLS_DOCK_COMMANDS
            .iter()
            .map(|&(dock, label)| e("", MoveTools(dock), view, label)),
    );
    entries.push(e(
        "",
        ToggleToolsCollapsed,
        view,
        CMD_TOGGLE_TOOLS_COLLAPSED,
    ));
    entries.extend(
        crate::bars::RailButton::ALL
            .iter()
            .map(|&b| e("", ToggleRailButton(b), view, b.toggle_label())),
    );
    entries.push(e("", ResetBarsLayout, view, CMD_RESET_BARS_LAYOUT));
    entries
}

#[cfg(test)]
mod tests {
    use super::{
        CONNECT_DB, CheckForUpdates, ConnectDatabase, GROUP_CONNECTION, InstallReadyUpdate,
        RestartToUpdate, ToggleAutoUpdate, TogglePasswordVisibility, UpdateOffers, catalog,
        palette_lists,
    };

    const NOTHING: UpdateOffers = UpdateOffers {
        restart: false,
        install: false,
    };
    const EVERYTHING: UpdateOffers = UpdateOffers {
        restart: true,
        install: true,
    };

    #[test]
    fn bar_layout_commands_are_in_the_view_group_of_the_palette() {
        use super::{MoveRail, MoveTools, ToggleRailButton, is_bars_action};
        use crate::bars::{RailButton, RailSide, ToolsDock};
        let bars: Vec<_> = catalog()
            .into_iter()
            .filter(|e| is_bars_action(e.action.as_ref()))
            .collect();
        // 2 lados + 4 bordas + recolher + 12 botões + restaurar
        assert_eq!(bars.len(), 2 + 4 + 1 + RailButton::ALL.len() + 1);
        for entry in &bars {
            assert_eq!(entry.group, crate::constants::GROUP_VIEW);
            assert!(entry.binding.is_none());
            assert!(palette_lists(entry, false, NOTHING));
        }
        let has = |a: &dyn gpui_kit::Action| bars.iter().any(|e| e.action.partial_eq(a));
        assert!(has(&MoveRail(RailSide::Right)));
        assert!(has(&MoveTools(ToolsDock::Bottom)));
        assert!(has(&ToggleRailButton(RailButton::Agent)));
        assert!(!is_bars_action(&CheckForUpdates));
    }

    /// Grupos recolhidos (#196): três comandos na paleta (categoria Canvas); `Shift+K` só alterna o
    /// recolhimento, com o canvas focado, sem colidir com `secondary-shift-k` (conexões salvas).
    #[test]
    fn group_collapse_commands_are_in_the_palette_and_shift_k_is_free() {
        use super::{CANVAS, CollapseAllGroups, ExpandAllGroups, ToggleGroupCollapse};
        let entries = catalog();
        for action in [
            &ToggleGroupCollapse as &dyn gpui_kit::Action,
            &CollapseAllGroups,
            &ExpandAllGroups,
        ] {
            let entry = entries
                .iter()
                .find(|e| e.action.partial_eq(action))
                .expect("comando de grupo no catálogo");
            assert_eq!(entry.group, "Canvas");
            assert_eq!(entry.context, CANVAS);
            assert!(palette_lists(entry, false, NOTHING));
        }
        let shift_k = gpui_kit::Keystroke::parse("shift-k").unwrap();
        let bound: Vec<_> = entries
            .iter()
            .filter(|e| {
                e.binding.as_ref().is_some_and(|b| {
                    b.match_keystrokes(std::slice::from_ref(&shift_k)) == Some(false)
                })
            })
            .collect();
        assert_eq!(bound.len(), 1);
        assert!(bound[0].action.partial_eq(&ToggleGroupCollapse));
    }

    #[test]
    fn report_issue_is_in_the_help_group_of_the_palette_without_shortcut() {
        let entry = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&super::ReportIssue))
            .expect("ReportIssue no catálogo");
        assert_eq!(entry.label, "Reportar problema");
        assert_eq!(entry.group, "Ajuda");
        assert!(entry.binding.is_none());
        assert!(palette_lists(&entry, false, NOTHING));
    }

    #[test]
    fn tools_grip_keys_only_bind_in_the_grip_context() {
        let bindings = super::tools_grip_bindings();
        assert_eq!(bindings.len(), 6);
    }

    #[test]
    fn password_toggle_is_registered_only_for_the_connect_dialog() {
        let entry = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&TogglePasswordVisibility))
            .expect("TogglePasswordVisibility no catálogo");
        assert_eq!(entry.context, CONNECT_DB);
        assert_eq!(entry.group, GROUP_CONNECTION);
        assert!(entry.binding.is_some());
        assert!(!palette_lists(&entry, false, NOTHING));
        assert!(palette_lists(&entry, true, NOTHING));
        let other = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&ConnectDatabase))
            .unwrap();
        assert!(palette_lists(&other, false, NOTHING));
    }

    #[test]
    fn update_actions_are_in_the_palette_without_conflicting_shortcuts() {
        for entry in catalog().into_iter().filter(|e| {
            e.action.partial_eq(&CheckForUpdates)
                || e.action.partial_eq(&RestartToUpdate)
                || e.action.partial_eq(&InstallReadyUpdate)
                || e.action.partial_eq(&ToggleAutoUpdate)
        }) {
            assert_ne!(entry.label, "");
            assert!(palette_lists(&entry, false, EVERYTHING));
        }
        let check = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&CheckForUpdates))
            .expect("CheckForUpdates no catálogo");
        assert_eq!(check.label, "Verificar atualizações");
        // "Reiniciar" só aparece na paleta quando há versão pendente
        let restart = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&RestartToUpdate))
            .expect("RestartToUpdate no catálogo");
        assert!(!palette_lists(&restart, false, NOTHING));
        assert!(palette_lists(&restart, false, EVERYTHING));
    }

    #[test]
    fn install_ready_update_is_a_palette_command_only_with_a_ready_update() {
        let install = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&InstallReadyUpdate))
            .expect("InstallReadyUpdate no catálogo");
        assert_eq!(install.label, "Instalar atualização (pede a senha)");
        assert_eq!(install.group, "Ajuda");
        // sem atalho (como as demais ações de atualização), mas alcançável só pelo teclado: a
        // paleta (Ctrl+K) lista e despacha a ação sem modal próprio
        assert!(install.binding.is_none());
        assert!(!palette_lists(&install, false, NOTHING));
        assert!(!palette_lists(
            &install,
            false,
            UpdateOffers {
                restart: true,
                install: false
            }
        ));
        assert!(palette_lists(
            &install,
            false,
            UpdateOffers {
                restart: false,
                install: true
            }
        ));
        // o "Reiniciar" não depende da instalação pronta
        let restart = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&RestartToUpdate))
            .expect("RestartToUpdate no catálogo");
        assert!(palette_lists(
            &restart,
            false,
            UpdateOffers {
                restart: true,
                install: false
            }
        ));
    }

    #[test]
    fn p2p_collab_commands_are_in_the_palette_with_exact_names_and_no_shortcut() {
        use super::{
            CollabAcceptAnswer, CollabForceRelay, CollabHostP2pRoom, CollabInviteDirect,
            CollabJoinRoom, CollabToggleP2p, GROUP_COLLAB,
        };
        let expected: [(&str, Box<dyn gpui_kit::Action>); 6] = [
            (
                "Colaboração: hospedar sala P2P",
                Box::new(CollabHostP2pRoom),
            ),
            (
                "Colaboração: alternar conexão direta (P2P)",
                Box::new(CollabToggleP2p),
            ),
            ("Colaboração: forçar via relay", Box::new(CollabForceRelay)),
            (
                "Colaboração: convidar sem servidor",
                Box::new(CollabInviteDirect),
            ),
            (
                "Colaboração: aceitar resposta de convidado",
                Box::new(CollabAcceptAnswer),
            ),
            ("Colaboração: entrar em sala", Box::new(CollabJoinRoom)),
        ];
        for (label, action) in expected {
            let entry = catalog()
                .into_iter()
                .find(|e| e.action.partial_eq(action.as_ref()))
                .unwrap_or_else(|| panic!("{label} ausente do catálogo"));
            assert_eq!(entry.label, label);
            assert_eq!(entry.group, GROUP_COLLAB);
            assert!(
                entry.binding.is_none(),
                "{label} não deve ter atalho próprio"
            );
            assert!(palette_lists(&entry, false, NOTHING));
        }
    }
}
