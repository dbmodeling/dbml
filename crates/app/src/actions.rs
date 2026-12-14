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
        SaveFile,
        Undo,
        Redo,
        Quit,
        OpenPalette,
        QuickSearch,
        ShowShortcuts,
        ShowTour,
        ShowWhatsNew,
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
        ToggleAutoUpdate,
        CopyTables,
        CutTables,
        PasteTables,
        SelectAllTables,
        CycleDetail,
        CycleAllDetail,
        OpenContextMenu,
    ]
);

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

/// A paleta lista a ação? As do modal de conexão só enquanto ele está aberto; "Reiniciar para
/// atualizar" só quando há versão instalada aguardando o reinício.
#[must_use]
pub fn palette_lists(entry: &Entry, connect_dialog_open: bool, restart_ready: bool) -> bool {
    if entry.action.partial_eq(&RestartToUpdate) {
        return restart_ready;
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
        let context = if key.starts_with("ctrl") || key.starts_with("alt") {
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
        // Sem atalho próprio (como Tour e Novidades): todas as três ficam na paleta (Ctrl+K) e no
        // menu do projeto; "Reiniciar" aparece na paleta e na title bar só com versão pendente.
        e("", CheckForUpdates, "Ajuda", "Verificar atualizações"),
        e("", RestartToUpdate, "Ajuda", crate::updater_ui::KEY_RESTART),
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
    entries
}

#[cfg(test)]
mod tests {
    use super::{
        CONNECT_DB, CheckForUpdates, ConnectDatabase, GROUP_CONNECTION, RestartToUpdate,
        ToggleAutoUpdate, TogglePasswordVisibility, catalog, palette_lists,
    };

    #[test]
    fn password_toggle_is_registered_only_for_the_connect_dialog() {
        let entry = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&TogglePasswordVisibility))
            .expect("TogglePasswordVisibility no catálogo");
        assert_eq!(entry.context, CONNECT_DB);
        assert_eq!(entry.group, GROUP_CONNECTION);
        assert!(entry.binding.is_some());
        assert!(!palette_lists(&entry, false, false));
        assert!(palette_lists(&entry, true, false));
        let other = catalog()
            .into_iter()
            .find(|e| e.action.partial_eq(&ConnectDatabase))
            .unwrap();
        assert!(palette_lists(&other, false, false));
    }

    #[test]
    fn update_actions_are_in_the_palette_without_conflicting_shortcuts() {
        for entry in catalog().into_iter().filter(|e| {
            e.action.partial_eq(&CheckForUpdates)
                || e.action.partial_eq(&RestartToUpdate)
                || e.action.partial_eq(&ToggleAutoUpdate)
        }) {
            assert_ne!(entry.label, "");
            assert!(palette_lists(&entry, false, true));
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
        assert!(!palette_lists(&restart, false, false));
        assert!(palette_lists(&restart, false, true));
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
            assert!(palette_lists(&entry, false, false));
        }
    }
}
