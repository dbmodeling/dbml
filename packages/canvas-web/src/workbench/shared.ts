/**
 * Utilitários e tabelas estáticas compartilhados pelos controllers do workbench.
 */

import { Diagnostic } from '../types';
import { iconSvg, IconName } from '../icons';
import { ActionId } from '../actions';
import { t } from '../i18n';

export const esc = (s: string): string =>
  String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
/** Trap do Wasm (`panic = "abort"` vira `RuntimeError: unreachable`): a instância não é mais confiável. */
export function isFatalWasmError(e: unknown): boolean {
  if (typeof WebAssembly !== 'undefined' && e instanceof WebAssembly.RuntimeError) return true;
  const message = e instanceof Error ? e.message : '';
  return /^(unreachable|memory access out of bounds|recursive use of an object)/i.test(message);
}
/** `true` se `el` é um campo de texto (ou o editor DBML): os atalhos do canvas não podem roubar suas teclas. */
export function isTextEntry(el: Element | null): boolean {
  if (!el) return false;
  return el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT' || (el as HTMLElement).isContentEditable === true;
}
export const errorMessage = (e: unknown): string => (e instanceof Error ? e.message : String(e));
export const ICON = (n: IconName, s = 16, c = 'currentColor'): string => iconSvg(n, s, c);
export const IDENT = /^[\p{L}\p{N}_]+$/u;
export const UI_STEPS = [1, 1.15, 1.3];

export function diagnosticLabels(diags: Diagnostic[]): { status: string; footer: string } {
  const errors = diags.filter((d) => d.severity === 'error').length;
  const warnings = diags.filter((d) => d.severity === 'warning').length;
  const total = errors + warnings;
  return {
    status: `${total} ${t(total === 1 ? 'problema' : 'problemas')}`,
    footer: errors ? `${errors} ${t(errors === 1 ? 'problema' : 'problemas')}` : warnings ? `${warnings} ${t(warnings === 1 ? 'aviso' : 'avisos')}` : t('Modelo válido'),
  };
}

export const ACTION_ICON: Partial<Record<ActionId, IconName>> = {
  NewFile: 'FilePlus', SaveFile: 'Save', ExportDbml: 'FileDown', ImportSqlDdl: 'FileInput', ConnectDatabase: 'Database',
  Undo: 'Undo2', Redo: 'Redo2', FormatDocument: 'WandSparkles', ShowFiles: 'Folder', ShowSchema: 'Table2', ShowConnections: 'Server',
  ShowProblems: 'TriangleAlert', ConnectToConnection: 'PlugZap', SaveCurrentConnection: 'Save', NewConnection: 'Plus',
  NewConnectionGroup: 'FolderPlus', ReimportFromOrigin: 'RefreshCw', CompareWithOrigin: 'GitCompare', ToggleTheme: 'SunMoon', ToggleEditor: 'Braces', ToggleSidebar: 'PanelLeft',
  ToggleInspector: 'PanelRight', ToggleLegend: 'Info', ToggleMinimap: 'Frame', ToolSelect: 'MousePointer2', ToolHand: 'Hand', FitView: 'Scan',
  Relayout: 'LayoutGrid', ZoomIn: 'ZoomIn', ZoomOut: 'ZoomOut', Deselect: 'SquareDashed', NewTable: 'SquarePlus',
  NewEnum: 'List', DeleteSelection: 'Trash', RenameSelected: 'Pencil', GroupSelection: 'Group', UngroupSelection: 'Group',
  ExportSqlPostgres: 'Database', ExportSqlMysql: 'Database', ExportSqlSqlite: 'Database', ExportSqlSqlServer: 'Database',
  ExportSqlOracle: 'Database', ExportMermaid: 'GitFork', ExportDocsHtml: 'FileCode', ExportDocsMarkdown: 'FileCode',
  ExportPng: 'Image', ExportJpeg: 'Image', ExportSvg: 'PenTool',
  OpenPalette: 'Command', QuickSearch: 'Search', ToggleFocusMode: 'Scan', ToggleDiff: 'GitCompare', CompareDatabase: 'Database', GenerateMigration: 'Database', CycleFocusDepth: 'Layers',
  CopyTables: 'Copy', DuplicateTables: 'Copy', SelectAllTables: 'SquareDashed', ShowShortcuts: 'Keyboard', ShowTour: 'Info', ShowWhatsNew: 'WandSparkles', OpenSample: 'FileCode', ReportIssue: 'TriangleAlert', AddPresetUuidPk: 'Fingerprint', AddPresetBigIntPk: 'KeyRound',
  AddPresetTimestamps: 'Clock', AddPresetSoftDelete: 'Archive',
  ToggleGroupCollapse: 'ChevronsUpDown', CollapseAllGroups: 'Layers', ExpandAllGroups: 'Layers',
};

/** Seção Exibir do menu principal (hospeda o submenu Aparência) e atributo que mantém o menu aberto após o clique. */
export const MAIN_MENU_VIEW = 'Exibir';
export const KEEP_MENU_ATTR = ' data-keep-main="1"';

/** Submenus do menu principal (hambúrguer); a paleta continua listando todo o catálogo. */
export const MAIN_MENU: ReadonlyArray<readonly [string, IconName, ActionId[]]> = [
  ['Arquivo', 'File', ['NewFile', 'SaveFile', 'ExportDbml', 'ImportSqlDdl', 'ConnectDatabase']],
  ['Editar', 'Pencil', ['Undo', 'Redo', 'FormatDocument']],
  [MAIN_MENU_VIEW, 'PanelsTopLeft', ['ShowFiles', 'ShowSchema', 'ShowProblems', 'ToggleDiff', 'CompareDatabase', 'GenerateMigration', 'ToggleTheme', 'ToggleEditor', 'ToggleSidebar', 'ToggleInspector', 'ToggleAgentPanel', 'AuthenticateAcpAgent', 'StopAcpAgent', 'ToggleLegend']],
  ['Canvas', 'Frame', ['ToolSelect', 'ToolHand', 'FitView', 'Relayout', 'ZoomIn', 'ZoomOut', 'ToggleLineage', 'Deselect']],
  ['Tabelas', 'Table2', ['NewTable', 'NewEnum', 'DeleteSelection', 'RenameSelected', 'GroupSelection', 'UngroupSelection']],
];

export const EXPORT_CODE_ROWS: ReadonlyArray<readonly [ActionId, string, string]> = [
  ['ExportSqlPostgres', 'PostgreSQL', '.sql'], ['ExportSqlMysql', 'MySQL', '.sql'], ['ExportSqlSqlite', 'SQLite', '.sql'],
  ['ExportSqlSqlServer', 'SQL Server', '.sql'], ['ExportSqlOracle', 'Oracle', '.sql'], ['ExportMermaid', 'Mermaid erDiagram', '.mmd'],
  ['ExportDocsHtml', 'Documentation (HTML)', '.html'], ['ExportDocsMarkdown', 'Documentation (Markdown)', '.md'],
];
export const EXPORT_IMAGE_ROWS: ReadonlyArray<readonly [ActionId, string, string, string]> = [
  ['ExportPng', 'PNG', 'Raster · resolução 2×', '.png'], ['ExportJpeg', 'JPEG', 'Raster · fundo sólido', '.jpg'],
  ['ExportSvg', 'SVG vetorial', 'Escalável, editável', '.svg'],
];

/** Máscara de regiões sujas para evitar reconstruir todo o DOM a cada quadro (#108). */
export const Dirty = {
  Camera: 1 << 0,
  World: 1 << 1,
  Titlebar: 1 << 2,
  Rails: 1 << 3,
  Sidebar: 1 << 4,
  Editor: 1 << 5,
  Inspector: 1 << 6,
  Islands: 1 << 7,
  Status: 1 << 8,
  Legend: 1 << 9,
  Theme: 1 << 10,
  Chrome:
    (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10),
  All: (1 << 11) - 1,
} as const;
