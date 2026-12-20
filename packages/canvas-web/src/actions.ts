/**
 * Catálogo unificado de ações e atalhos de teclado.
 * Espelho de `crates/app/src/actions.rs` (rótulos em pt-BR).
 */

export type ActionId =
  | 'NewFile'
  | 'SaveFile'
  | 'ExportDbml'
  | 'RestoreDraft'
  | 'DiscardDraft'
  | 'Undo'
  | 'Redo'
  | 'ShowFiles'
  | 'ShowSchema'
  | 'ShowConnections'
  | 'ShowProblems'
  | 'ToggleTheme'
  | 'ThemeLight' | 'ThemeDark' | 'LanguagePortuguese' | 'LanguageEnglish'
  | 'ShowDiagramView'
  | 'ShowSplitView'
  | 'FilterExplorer'
  | 'ToggleEditor'
  | 'ToggleSidebar'
  | 'ToggleInspector'
  | 'ToggleAgentPanel'
  | 'AuthenticateAcpAgent'
  | 'StopAcpAgent'
  | 'ToggleCollabPopover'
  | 'CollabHostP2pRoom'
  | 'CollabToggleP2p'
  | 'CollabForceRelay'
  | 'CollabInviteDirect'
  | 'CollabAcceptDirectAnswer'
  | 'CollabJoinRoom'
  | 'ToggleLegend'
  | 'ToggleMinimap'
  | 'ToggleLineage'
  | 'ToggleSqlRecords'
  | 'FitView'
  | 'Relayout'
  | 'ZoomIn'
  | 'ZoomOut'
  | 'ToolSelect'
  | 'ToolHand'
  | 'Deselect'
  | 'ToggleEdgeStraight'
  | 'ResetEdgeCurve'
  | 'GroupSelection'
  | 'UngroupSelection'
  | 'NewTable'
  | 'NewEnum'
  | 'DeleteSelection'
  | 'RenameSelected'
  | 'CopyTables'
  | 'CutTables'
  | 'PasteTables'
  | 'DuplicateTables'
  | 'SelectAllTables'
  | 'CycleCardDetail'
  | 'CycleAllCardDetail'
  | 'ToggleGridSnap'
  | 'ToggleGroupCollapse'
  | 'CollapseAllGroups'
  | 'ExpandAllGroups'
  | 'RevealInDbml'
  | 'OpenContextMenu'
  | 'AlignLeft' | 'AlignCenterX' | 'AlignRight' | 'AlignTop' | 'AlignCenterY' | 'AlignBottom'
  | 'DistributeX' | 'DistributeY'
  | 'FormatDocument'
  | 'MoveLineUp'
  | 'MoveLineDown'
  | 'ZoomInUi'
  | 'ZoomOutUi'
  | 'ResetUiZoom'
  | 'ToggleAutoCollapseInspector'
  | 'OpenPalette'
  | 'QuickSearch'
  | 'ToggleFocusMode'
  | 'ToggleDiff'
  | 'CompareDatabase'
  | 'GenerateMigration'
  | 'CycleFocusDepth'
  | 'ShowShortcuts'
  | 'ShowTour'
  | 'ShowWhatsNew'
  | 'OpenSample'
  | 'ReportIssue'
  | 'ExportSvg'
  | 'ExportPng'
  | 'ExportJpeg'
  | 'ExportMermaid'
  | 'ExportDocsHtml'
  | 'ExportDocsMarkdown'
  | 'ExportSqlPostgres'
  | 'ExportSqlMysql'
  | 'ExportSqlSqlite'
  | 'ExportSqlSqlServer'
  | 'ExportSqlOracle'
  | 'ImportSqlDdl'
  | 'ConnectDatabase'
  | 'ConnectToConnection'
  | 'SaveCurrentConnection'
  | 'NewConnection'
  | 'NewConnectionGroup'
  | 'ReimportFromOrigin'
  | 'CompareWithOrigin'
  | 'ToggleConnectPassword'
  | 'AddPresetUuidPk'
  | 'AddPresetBigIntPk'
  | 'AddPresetTimestamps'
  | 'AddPresetSoftDelete'
  | 'RailMoveLeft' | 'RailMoveRight'
  | 'ToolsDockLeft' | 'ToolsDockRight' | 'ToolsDockTop' | 'ToolsDockBottom'
  | 'ToolsToggleCollapsed'
  | 'RestoreBarsLayout'
  | RailToggleActionId;

/** Ações de mostrar/ocultar cada botão do rail (`Rail: mostrar/ocultar <botão>`). */
export type RailToggleActionId =
  | 'RailToggleFiles' | 'RailToggleSchema' | 'RailToggleProblems' | 'RailToggleEditor' | 'RailToggleDiff'
  | 'RailToggleConnect' | 'RailToggleImport' | 'RailToggleExportDbml' | 'RailToggleExportCode'
  | 'RailToggleExportImage' | 'RailToggleAgent' | 'RailToggleTheme' | 'RailToggleShortcuts';

export const RAIL_TOGGLE_ACTION: Record<RailHideableId, RailToggleActionId> = {
  [RAIL_BUTTON.FILES]: 'RailToggleFiles',
  [RAIL_BUTTON.SCHEMA]: 'RailToggleSchema',
  [RAIL_BUTTON.PROBLEMS]: 'RailToggleProblems',
  [RAIL_BUTTON.EDITOR]: 'RailToggleEditor',
  [RAIL_BUTTON.DIFF]: 'RailToggleDiff',
  [RAIL_BUTTON.CONNECT]: 'RailToggleConnect',
  [RAIL_BUTTON.IMPORT]: 'RailToggleImport',
  [RAIL_BUTTON.EXPORT_DBML]: 'RailToggleExportDbml',
  [RAIL_BUTTON.EXPORT_CODE]: 'RailToggleExportCode',
  [RAIL_BUTTON.EXPORT_IMAGE]: 'RailToggleExportImage',
  [RAIL_BUTTON.AGENT]: 'RailToggleAgent',
  [RAIL_BUTTON.THEME]: 'RailToggleTheme',
  [RAIL_BUTTON.SHORTCUTS]: 'RailToggleShortcuts',
};

/** Inverso de `RAIL_TOGGLE_ACTION`: botão do rail de uma ação de mostrar/ocultar. */
export function railButtonOfAction(id: ActionId): RailHideableId | undefined {
  return RAIL_HIDEABLE.find((b) => RAIL_TOGGLE_ACTION[b] === id);
}

export const RAIL_SIDE_ACTION: Record<RailSide, ActionId> = {
  [RAIL_SIDE.LEFT]: 'RailMoveLeft',
  [RAIL_SIDE.RIGHT]: 'RailMoveRight',
};

export const TOOLS_DOCK_ACTION: Record<ToolsDock, ActionId> = {
  [TOOLS_DOCK.LEFT]: 'ToolsDockLeft',
  [TOOLS_DOCK.RIGHT]: 'ToolsDockRight',
  [TOOLS_DOCK.TOP]: 'ToolsDockTop',
  [TOOLS_DOCK.BOTTOM]: 'ToolsDockBottom',
};

/** Presets de coluna: ação → id do preset e rótulo (iguais a `ColumnPreset` em `dbml-edit`). */
export const COLUMN_PRESET_ACTIONS: { action: ActionId; preset: ColumnPresetId; label: string }[] = [
  { action: 'AddPresetUuidPk', preset: 'uuid_pk', label: 'UUID PK' },
  { action: 'AddPresetBigIntPk', preset: 'bigint_pk', label: 'BigInt PK' },
  { action: 'AddPresetTimestamps', preset: 'timestamps', label: 'Timestamps' },
  { action: 'AddPresetSoftDelete', preset: 'soft_delete', label: 'Soft Delete' },
];

import type { ArrangeHow, ColumnPresetId } from './types';
import { COLLAB_PALETTE, GROUP_COLLAPSE_UI, RAIL_BUTTON, RAIL_BUTTON_LABEL, RAIL_HIDEABLE, TOOLS_DOCK, RAIL_SIDE } from './constants';
import type { RailHideableId, RailSide, ToolsDock } from './constants';
import { t } from './i18n';
import { formatShortcutKeys } from './platform';

/** Ações de alinhar/distribuir: `how` do `arrange_cards` do núcleo. */
export const ARRANGE_ACTIONS: Partial<Record<ActionId, ArrangeHow>> = {
  AlignLeft: 'left',
  AlignCenterX: 'center_x',
  AlignRight: 'right',
  AlignTop: 'top',
  AlignCenterY: 'center_y',
  AlignBottom: 'bottom',
  DistributeX: 'distribute_x',
  DistributeY: 'distribute_y',
};

/** Atalhos da área de transferência: tratados pelos eventos DOM `copy`/`cut`/`paste`, não por `keydown`. */
export const CLIPBOARD_ACTIONS: readonly ActionId[] = ['CopyTables', 'CutTables', 'PasteTables'];

/** Atalhos que nunca valem dentro de campo de texto ou do editor DBML. */
export const TEXT_FIELD_YIELD_ACTIONS: readonly ActionId[] = [...CLIPBOARD_ACTIONS, 'DuplicateTables', 'SelectAllTables'];

/** Dicas de atalho sem ação própria (listadas só na ajuda de atalhos). */
export const SHORTCUT_HINTS: ReadonlyArray<{ group: string; label: string; displayKeys: string[] }> = [
  { group: 'Canvas', label: 'Mover tabelas selecionadas (8)', displayKeys: ['←', '↑', '→', '↓'] },
  { group: 'Canvas', label: 'Mover tabelas selecionadas (1)', displayKeys: ['Shift', '←', '↑', '→', '↓'] },
];

export type KeyContext = 'Shell' | 'Canvas';

/** Grupos dos dropdowns de exportação (iguais aos de `crates/app/src/actions.rs`). */
export const GROUP_EXPORT_CODE = 'Exportar código';
export const GROUP_EXPORT_IMAGE = 'Exportar imagem';

export interface ActionEntry {
  id: ActionId;
  key: string;
  displayKeys: string[];
  group: string;
  label: string;
  context: KeyContext;
}

/** Ações do painel de agente: somem na demo pública (`--public-demo`), que não tem agente. */
export const AGENT_ACTIONS: readonly ActionId[] = ['ToggleAgentPanel', 'AuthenticateAcpAgent', 'StopAcpAgent'];

export function catalog(): ActionEntry[] {
  const e = (
    key: string,
    displayKeys: string[],
    id: ActionId,
    group: string,
    label: string
  ): ActionEntry => {
    const context: KeyContext =
      key.startsWith('ctrl') || key.startsWith('alt') ? 'Shell' : 'Canvas';
    return { id, key, displayKeys: formatShortcutKeys(displayKeys), group: t(group), label: t(label), context };
  };

  return [
    e('ctrl-n', ['Ctrl', 'N'], 'NewFile', 'Arquivo', 'Novo arquivo'),
    e('ctrl-s', ['Ctrl', 'S'], 'SaveFile', 'Arquivo', 'Salvar'),
    e('', [], 'ExportDbml', 'Arquivo', 'Exportar DBML (.dbml)'),
    e('', [], 'RestoreDraft', 'Arquivo', 'Restaurar rascunho local'),
    e('', [], 'DiscardDraft', 'Arquivo', 'Descartar rascunho local'),
    e('', [], 'ImportSqlDdl', 'Arquivo', 'Importar SQL DDL…'),
    e('', [], 'ConnectDatabase', 'Arquivo', 'Conectar ao banco…'),
    e('', [], 'ConnectToConnection', 'Arquivo', 'Conectar a…'),
    e('', [], 'SaveCurrentConnection', 'Arquivo', 'Salvar conexão atual'),
    e('', [], 'NewConnection', 'Arquivo', 'Nova conexão…'),
    e('', [], 'NewConnectionGroup', 'Arquivo', 'Novo grupo…'),
    e('', [], 'ReimportFromOrigin', 'Arquivo', 'Reimportar do banco'),
    e('', [], 'CompareWithOrigin', 'Exibir', 'Comparar com banco de origem'),
    e('', [], 'ToggleConnectPassword', 'Arquivo', 'Mostrar/ocultar senha da conexão'),
    ...COLUMN_PRESET_ACTIONS.map((p) => e('', [], p.action, 'Editar', t('Adicionar predefinição de coluna: {}', p.label))),
    e('ctrl-z', ['Ctrl', 'Z'], 'Undo', 'Editar', 'Desfazer'),
    e('ctrl-shift-z', ['Ctrl', 'Shift', 'Z'], 'Redo', 'Editar', 'Refazer'),
    e('ctrl-shift-e', ['Ctrl', 'Shift', 'E'], 'ShowFiles', 'Exibir', 'Mostrar arquivos do projeto'),
    e('ctrl-shift-d', ['Ctrl', 'Shift', 'D'], 'ShowSchema', 'Exibir', 'Mostrar esquema (tabelas)'),
    e('ctrl-shift-o', ['Ctrl', 'Shift', 'O'], 'ShowConnections', 'Exibir', 'Mostrar conexões'),
    e('ctrl-shift-m', ['Ctrl', 'Shift', 'M'], 'ShowProblems', 'Exibir', 'Mostrar problemas'),
    e('', [], 'ThemeLight', 'Aparência', 'Tema: Claro'),
    e('', [], 'ThemeDark', 'Aparência', 'Tema: Escuro'),
    e('', [], 'LanguagePortuguese', 'Aparência', 'Idioma: Português (Brasil)'),
    e('', [], 'LanguageEnglish', 'Aparência', 'Language: English'),
    e('ctrl-t', ['Ctrl', 'T'], 'ToggleTheme', 'Exibir', 'Alternar tema claro/escuro'),
    e('ctrl-1', ['Ctrl', '1'], 'ShowDiagramView', 'Exibir', 'Visão Diagrama'),
    e('ctrl-2', ['Ctrl', '2'], 'ShowSplitView', 'Exibir', 'Visão Dividido · DBML'),
    e('ctrl-shift-f', ['Ctrl', 'Shift', 'F'], 'FilterExplorer', 'Exibir', 'Filtrar tabelas no Explorador'),
    e('ctrl-e', ['Ctrl', 'E'], 'ToggleEditor', 'Exibir', 'Alternar editor DBML'),
    e('ctrl-b', ['Ctrl', 'B'], 'ToggleSidebar', 'Exibir', 'Alternar barra lateral'),
    e('ctrl-i', ['Ctrl', 'I'], 'ToggleInspector', 'Exibir', 'Alternar inspetor'),
    e('ctrl-shift-a', ['Ctrl', 'Shift', 'A'], 'ToggleAgentPanel', 'Exibir', 'Alternar agente ACP'),
    e('', [], 'AuthenticateAcpAgent', 'Exibir', 'Autenticar agente ACP'),
    e('', [], 'StopAcpAgent', 'Exibir', 'Parar agente ACP'),
    e('', [], 'CollabHostP2pRoom', COLLAB_PALETTE.GROUP, COLLAB_PALETTE.HOST_P2P_ROOM),
    e('', [], 'CollabToggleP2p', COLLAB_PALETTE.GROUP, COLLAB_PALETTE.TOGGLE_P2P),
    e('', [], 'CollabForceRelay', COLLAB_PALETTE.GROUP, COLLAB_PALETTE.FORCE_RELAY),
    e('', [], 'CollabInviteDirect', COLLAB_PALETTE.GROUP, COLLAB_PALETTE.INVITE_DIRECT),
    e('', [], 'CollabAcceptDirectAnswer', COLLAB_PALETTE.GROUP, COLLAB_PALETTE.ACCEPT_ANSWER),
    e('', [], 'CollabJoinRoom', COLLAB_PALETTE.GROUP, COLLAB_PALETTE.JOIN_ROOM),
    e('ctrl-shift-l', ['Ctrl', 'Shift', 'L'], 'ToggleLegend', 'Exibir', 'Alternar legenda'),
    e('m', ['M'], 'ToggleMinimap', 'Canvas', 'Alternar minimapa'),
    e('', [], 'ToggleLineage', 'Canvas', 'Mostrar/ocultar linhagem'),
    e('', [], 'ToggleSqlRecords', 'Arquivo', 'Exportar SQL: incluir dados de exemplo'),
    e('v', ['V'], 'ToolSelect', 'Canvas', 'Ferramenta Selecionar'),
    e('h', ['H'], 'ToolHand', 'Canvas', 'Ferramenta Mão (mover a vista)'),
    e('shift-1', ['Shift', '1'], 'FitView', 'Canvas', 'Ajustar à tela'),
    e('ctrl-l', ['Ctrl', 'L'], 'Relayout', 'Canvas', 'Auto-layout'),
    e('ctrl-=', ['Ctrl', '='], 'ZoomIn', 'Canvas', 'Aumentar zoom'),
    e('ctrl--', ['Ctrl', '-'], 'ZoomOut', 'Canvas', 'Diminuir zoom'),
    e('', [], 'ToggleEdgeStraight', 'Relação', 'Relação: reta/curva'),
    e('', [], 'ResetEdgeCurve', 'Relação', 'Relação: restaurar curva automática'),
    e('escape', ['Esc'], 'Deselect', 'Canvas', 'Limpar seleção'),
    e('t', ['T'], 'NewTable', 'Canvas', 'Nova tabela'),
    e('e', ['E'], 'NewEnum', 'Canvas', 'Novo enum'),
    e('delete', ['Del'], 'DeleteSelection', 'Canvas', 'Excluir tabelas selecionadas'),
    e('f2', ['F2'], 'RenameSelected', 'Canvas', 'Renomear tabela'),
    e('ctrl-c', ['Ctrl', 'C'], 'CopyTables', 'Editar', 'Copiar tabelas'),
    e('ctrl-x', ['Ctrl', 'X'], 'CutTables', 'Editar', 'Recortar tabelas'),
    e('ctrl-v', ['Ctrl', 'V'], 'PasteTables', 'Editar', 'Colar tabelas'),
    e('ctrl-d', ['Ctrl', 'D'], 'DuplicateTables', 'Editar', 'Duplicar tabelas'),
    e('ctrl-a', ['Ctrl', 'A'], 'SelectAllTables', 'Editar', 'Selecionar todas as tabelas'),
    e('c', ['C'], 'CycleCardDetail', 'Canvas', 'Alternar detalhe do cartão'),
    e('', [], 'CycleAllCardDetail', 'Canvas', 'Alternar detalhe de todas as tabelas'),
    e('', [], 'ToggleGridSnap', 'Canvas', 'Alinhar à grade'),
    // `Shift+K` sem Ctrl: livre no Web e no Desktop (lá `secondary-shift-k` é outra ação)
    e(GROUP_COLLAPSE_UI.KEY_TOGGLE, ['Shift', 'K'], 'ToggleGroupCollapse', 'Canvas', GROUP_COLLAPSE_UI.LABEL_TOGGLE),
    e('', [], 'CollapseAllGroups', 'Canvas', GROUP_COLLAPSE_UI.LABEL_COLLAPSE_ALL),
    e('', [], 'ExpandAllGroups', 'Canvas', GROUP_COLLAPSE_UI.LABEL_EXPAND_ALL),
    e('', [], 'RevealInDbml', 'Canvas', 'Ver tabela no DBML'),
    e('', ['Shift', 'F10'], 'OpenContextMenu', 'Canvas', 'Abrir menu de contexto'),
    e('', [], 'AlignLeft', 'Alinhar', 'Alinhar à esquerda'),
    e('', [], 'AlignCenterX', 'Alinhar', 'Centralizar na horizontal'),
    e('', [], 'AlignRight', 'Alinhar', 'Alinhar à direita'),
    e('', [], 'AlignTop', 'Alinhar', 'Alinhar ao topo'),
    e('', [], 'AlignCenterY', 'Alinhar', 'Centralizar na vertical'),
    e('', [], 'AlignBottom', 'Alinhar', 'Alinhar à base'),
    e('', [], 'DistributeX', 'Alinhar', 'Distribuir na horizontal'),
    e('', [], 'DistributeY', 'Alinhar', 'Distribuir na vertical'),
    e('ctrl-g', ['Ctrl', 'G'], 'GroupSelection', 'Canvas', 'Agrupar tabelas selecionadas'),
    e('ctrl-shift-g', ['Ctrl', 'Shift', 'G'], 'UngroupSelection', 'Canvas', 'Desagrupar tabela'),
    e(
      'ctrl-shift-=',
      ['Ctrl', 'Shift', '='],
      'ZoomInUi',
      'Aparência',
      'Aumentar escala da interface (fontes e ícones)'
    ),
    e(
      'ctrl-shift--',
      ['Ctrl', 'Shift', '-'],
      'ZoomOutUi',
      'Aparência',
      'Diminuir escala da interface (fontes e ícones)'
    ),
    e('ctrl-shift-0', ['Ctrl', 'Shift', '0'], 'ResetUiZoom', 'Aparência', 'Redefinir escala da interface'),
    e(
      'ctrl-shift-i',
      ['Ctrl', 'Shift', 'I'],
      'ToggleAutoCollapseInspector',
      'Exibir',
      'Recolher inspetor automaticamente sem seleção'
    ),
    e('', [], 'RailMoveLeft', 'Exibir', 'Rail: mover para a esquerda'),
    e('', [], 'RailMoveRight', 'Exibir', 'Rail: mover para a direita'),
    e('', [], 'ToolsDockLeft', 'Exibir', 'Ferramentas: mover para a esquerda'),
    e('', [], 'ToolsDockRight', 'Exibir', 'Ferramentas: mover para a direita'),
    e('', [], 'ToolsDockTop', 'Exibir', 'Ferramentas: mover para o topo'),
    e('', [], 'ToolsDockBottom', 'Exibir', 'Ferramentas: mover para a base'),
    e('', [], 'ToolsToggleCollapsed', 'Exibir', 'Ferramentas: recolher/expandir'),
    ...RAIL_HIDEABLE.map((b) => e('', [], RAIL_TOGGLE_ACTION[b], 'Exibir', t('Rail: mostrar/ocultar {}', t(RAIL_BUTTON_LABEL[b])))),
    e('', [], 'RestoreBarsLayout', 'Exibir', 'Layout: restaurar padrão'),
    e('alt-shift-f', ['Alt', 'Shift', 'F'], 'FormatDocument', 'Editor', 'Formatar documento'),
    e('alt-up', ['Alt', '↑'], 'MoveLineUp', 'Editor', 'Mover linha para cima'),
    e('alt-down', ['Alt', '↓'], 'MoveLineDown', 'Editor', 'Mover linha para baixo'),
    e('', [], 'ExportSqlPostgres', GROUP_EXPORT_CODE, 'Exportar código: PostgreSQL (.sql)'),
    e('', [], 'ExportSqlMysql', GROUP_EXPORT_CODE, 'Exportar código: MySQL (.sql)'),
    e('', [], 'ExportSqlSqlite', GROUP_EXPORT_CODE, 'Exportar código: SQLite (.sql)'),
    e('', [], 'ExportSqlSqlServer', GROUP_EXPORT_CODE, 'Exportar código: SQL Server (.sql)'),
    e('', [], 'ExportSqlOracle', GROUP_EXPORT_CODE, 'Exportar código: Oracle (.sql)'),
    e('', [], 'ExportMermaid', GROUP_EXPORT_CODE, 'Exportar código: Mermaid erDiagram (.mmd)'),
    e('', [], 'ExportDocsHtml', GROUP_EXPORT_CODE, 'Exportar documentação: HTML (.html)'),
    e('', [], 'ExportDocsMarkdown', GROUP_EXPORT_CODE, 'Exportar documentação: Markdown (.md)'),
    e('', [], 'ExportPng', GROUP_EXPORT_IMAGE, 'Exportar imagem: PNG'),
    e('', [], 'ExportJpeg', GROUP_EXPORT_IMAGE, 'Exportar imagem: JPEG'),
    e('', [], 'ExportSvg', GROUP_EXPORT_IMAGE, 'Exportar imagem: SVG vetorial'),
    e('ctrl-k', ['Ctrl', 'K'], 'OpenPalette', 'Ajuda', 'Paleta de comandos'),
    e('ctrl-f', ['Ctrl', 'F'], 'QuickSearch', 'Exibir', 'Busca rápida (tabelas, colunas, enums)'),
    e('f', ['F'], 'ToggleFocusMode', 'Canvas', 'Modo Foco (vizinhança FK)'),
    e('d', ['D'], 'ToggleDiff', 'Exibir', 'Comparar com o git HEAD'),
    e('', [], 'CompareDatabase', 'Exibir', 'Comparar com banco de dados'),
    e('', [], 'GenerateMigration', 'Exibir', 'Gerar migração SQL a partir da comparação'),
    e('shift-f', ['Shift', 'F'], 'CycleFocusDepth', 'Canvas', 'Modo Foco: alternar 1-hop / 2-hop'),
    e('ctrl-/', ['Ctrl', '/'], 'ShowShortcuts', 'Ajuda', 'Atalhos de teclado'),
    e('', [], 'ShowTour', 'Ajuda', 'Tour guiado'),
    e('', [], 'ShowWhatsNew', 'Ajuda', 'O que há de novo'),
    e('', [], 'OpenSample', 'Ajuda', 'Ver exemplo'),
    e('', [], 'ReportIssue', 'Ajuda', 'Reportar problema'),
  ];
}
