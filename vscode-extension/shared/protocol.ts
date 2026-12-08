/**
 * Protocolo tipado entre o host da extensão (`src/`) e o webview do diagrama (`webview/`).
 * Único lugar onde os nomes das mensagens existem como string. Não importa nada: roda tanto
 * no Node quanto no navegador.
 *
 * Convenção herdada do protocolo anterior: o webview envia `command`; o host responde com `type`.
 */

/** Id do elemento raiz do app dentro do HTML do webview. */
export const DIAGRAM_ROOT_ID = 'app';

/** Classe do placeholder de carregamento (estilizada pelo HTML do host). */
export const DIAGRAM_PLACEHOLDER_CLASS = 'diagram-placeholder';

/**
 * `true` quando `@vscode/codicons` está empacotado em `dist/` e o HTML referencia o CSS. Fonte única:
 * o host decide se inclui o `<link>`, a barra do diagrama decide entre ícone e texto.
 * TODO(ticket 05): ligar quando `@vscode/codicons` entrar nas `devDependencies`.
 */
export const WEBVIEW_CODICONS_BUNDLED = false;

/** Comandos enviados pelo webview ao host (campo `command`). */
export const DIAGRAM_COMMAND = {
  READY: 'ready',
  APPLY_PATCH: 'apply_patch',
  SAVE_LAYOUT: 'save_layout',
  DIAGNOSTICS: 'diagnostics',
  OUTLINE: 'outline',
  SELECTION_CHANGED: 'selection_changed',
  STATUS: 'status',
  EXPORT_FILE: 'export_file',
  /** Resposta a um `export_request` (ticket 11). */
  EXPORT_DATA: 'export_data',
  /** Pede ao host para abrir o fluxo nativo "Importar SQL DDL" (link do estado vazio do inspector). */
  IMPORT_SQL: 'import_sql',
  /** Pede ao host para criar uma nova tabela no diagrama ativo (botão do estado vazio do Properties). */
  NEW_TABLE: 'new_table',
} as const;
export type DiagramCommand = (typeof DIAGRAM_COMMAND)[keyof typeof DIAGRAM_COMMAND];

/** Eventos enviados pelo host ao webview (campo `type`). */
export const DIAGRAM_EVENT = {
  INIT: 'init',
  UPDATE: 'update',
  EXTERNAL_CHANGE: 'externalChange',
  RUN_ACTION: 'run_action',
  REVEAL: 'reveal',
  SET_ZOOM: 'set_zoom',
  RESULT: 'result',
  /** Pede ao diagrama a imagem do esquema (ticket 11). */
  EXPORT_REQUEST: 'export_request',
  /** Estado do documento ativo e seleção enviado à view Properties (ticket 13). */
  PROPERTIES_STATE: 'properties_state',
} as const;
export type DiagramEvent = (typeof DIAGRAM_EVENT)[keyof typeof DIAGRAM_EVENT];

/**
 * Ids das ações do diagrama (`run_action { id }`). Um único registro no webview (`webview/actions.ts`)
 * executa cada uma, venha ela da barra, de um atalho de canvas ou do host (command palette, menus).
 */
export const ACTION_ID = {
  SELECT_TOOL: 'SelectTool',
  HAND_TOOL: 'HandTool',
  NEW_TABLE: 'NewTable',
  NEW_ENUM: 'NewEnum',
  GROUP_SELECTION: 'GroupSelection',
  DELETE_SELECTION: 'DeleteSelection',
  RELAYOUT: 'Relayout',
  FOCUS_MODE: 'FocusMode',
  ZOOM_OUT: 'ZoomOut',
  ZOOM_IN: 'ZoomIn',
  ZOOM_FIT: 'ZoomFit',
  ZOOM_TO_SELECTION: 'ZoomToSelection',
} as const;
export type ActionId = (typeof ACTION_ID)[keyof typeof ACTION_ID];

const ACTION_IDS: readonly string[] = Object.values(ACTION_ID);
export const isActionId = (v: unknown): v is ActionId => typeof v === 'string' && ACTION_IDS.includes(v);

/** Tipos de elemento que o host pode revelar e que o diagrama pode selecionar. */
export const ELEMENT_KIND = {
  TABLE: 'table',
  ENUM: 'enum',
  REF: 'ref',
} as const;
export type ElementKind = (typeof ELEMENT_KIND)[keyof typeof ELEMENT_KIND];

/** `DiagramStatus.zoom` e o `value` numérico de `set_zoom` são fatores de escala (1 = 100%). */
/** Valor de `set_zoom` que pede ajustar o diagrama inteiro à janela. */
export const ZOOM_FIT = 'fit';
export type ZoomValue = number | typeof ZOOM_FIT;

// --- Formas comuns ---------------------------------------------------------------------------

export interface Position {
  line: number;
  character: number;
}
export interface Range {
  start: Position;
  end: Position;
}
export interface PatchMessage {
  range: Range;
  new_text: string;
  expected_source: string;
}
export interface DiagnosticMessage {
  severity: string;
  message: string;
  range: Range;
}

export interface OutlineGroup {
  name: string;
  tables: string[];
}
export interface OutlineColumn {
  name: string;
  type: string;
  pk?: boolean;
}
export interface OutlineTable {
  name: string;
  group?: string;
  columns: OutlineColumn[];
}
export interface OutlineEnum {
  name: string;
  values: string[];
}
export interface OutlineRefEnd {
  table: string;
  columns: string[];
}
export interface OutlineRef {
  name?: string;
  from: OutlineRefEnd;
  to: OutlineRefEnd;
  relation: string;
}
/** Estrutura do esquema enviada após cada parse bem-sucedido (alimenta as views nativas). */
export interface DiagramOutline {
  groups: OutlineGroup[];
  tables: OutlineTable[];
  enums: OutlineEnum[];
  refs: OutlineRef[];
}
export interface DiagramSelection {
  kind: ElementKind;
  name: string;
}
export interface DiagramStatus {
  tables: number;
  refs: number;
  zoom: number;
}

/** Estado completo do documento enviado ao diagrama. */
export interface DocumentSnapshot {
  documentId: string;
  version: number;
  saved: boolean;
  title: string;
  source: string;
  /** Conteúdo do sidecar de layout (`<schema>.dbml.layout.json`); `null` quando não existe. */
  layout?: unknown;
}

// --- Exportar imagem (ticket 11) ---------------------------------------------------------------

/** Formatos de imagem que o diagrama sabe gerar. */
export const EXPORT_IMAGE_FORMAT = {
  SVG: 'svg',
  PNG: 'png',
  JPEG: 'jpeg',
} as const;
export type ExportImageFormat = (typeof EXPORT_IMAGE_FORMAT)[keyof typeof EXPORT_IMAGE_FORMAT];

/** Como `data` está codificado: SVG segue como texto; PNG e JPEG como base64. */
export const EXPORT_ENCODING = {
  TEXT: 'text',
  BASE64: 'base64',
} as const;
export type ExportEncoding = (typeof EXPORT_ENCODING)[keyof typeof EXPORT_ENCODING];

/** Corpo do `export_data`: o conteúdo gerado ou o motivo da falha. */
export type ExportDataBody =
  | { format: ExportImageFormat; encoding: ExportEncoding; data: string; error?: undefined }
  | { format: ExportImageFormat; error: string };

const EXPORT_IMAGE_FORMATS: readonly string[] = Object.values(EXPORT_IMAGE_FORMAT);
const EXPORT_ENCODINGS: readonly string[] = Object.values(EXPORT_ENCODING);

export function isExportImageFormat(v: unknown): v is ExportImageFormat {
  return typeof v === 'string' && EXPORT_IMAGE_FORMATS.includes(v);
}

/** Valida o corpo de um `export_data` (campos fora do contrato são descartados). */
export function parseExportData(v: unknown): ExportDataBody | null {
  if (typeof v !== 'object' || v === null || Array.isArray(v)) return null;
  const raw = v as Record<string, unknown>;
  if (!isExportImageFormat(raw.format)) return null;
  if (typeof raw.error === 'string') return { format: raw.format, error: raw.error };
  if (typeof raw.data !== 'string' || typeof raw.encoding !== 'string' || !EXPORT_ENCODINGS.includes(raw.encoding)) return null;
  return { format: raw.format, encoding: raw.encoding as ExportEncoding, data: raw.data };
}

// --- Webview -> host -------------------------------------------------------------------------

interface WithId {
  /** Quando presente, o host confirma com `result` de mesmo `id`. */
  id?: number;
}

export type DiagramToHost =
  | ({ command: typeof DIAGRAM_COMMAND.READY } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.APPLY_PATCH; base_version: number; patch: PatchMessage } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.SAVE_LAYOUT; layout: Record<string, unknown> } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.DIAGNOSTICS; diagnostics: DiagnosticMessage[] } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.OUTLINE } & DiagramOutline & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.SELECTION_CHANGED; selection: DiagramSelection | null } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.STATUS } & DiagramStatus & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.EXPORT_FILE; filename: string; content: string; isBinary: boolean } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.EXPORT_DATA } & ExportDataBody & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.IMPORT_SQL } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.NEW_TABLE } & WithId);

// --- Host -> webview -------------------------------------------------------------------------

export type HostToDiagram =
  | ({ type: typeof DIAGRAM_EVENT.INIT } & DocumentSnapshot)
  | ({ type: typeof DIAGRAM_EVENT.UPDATE } & DocumentSnapshot)
  | ({ type: typeof DIAGRAM_EVENT.EXTERNAL_CHANGE } & Omit<DocumentSnapshot, 'layout'>)
  | { type: typeof DIAGRAM_EVENT.RUN_ACTION; id: string }
  | { type: typeof DIAGRAM_EVENT.REVEAL; kind: ElementKind; name: string }
  | { type: typeof DIAGRAM_EVENT.SET_ZOOM; value: ZoomValue }
  | { type: typeof DIAGRAM_EVENT.RESULT; id: number; version?: number; error?: string }
  | { type: typeof DIAGRAM_EVENT.EXPORT_REQUEST; id: number; format: ExportImageFormat };

/** Estado enviado pelo host à view Properties na Secondary Sidebar / painel (ticket 13). */
export interface PropertiesStateMessage {
  type: typeof DIAGRAM_EVENT.PROPERTIES_STATE;
  documentId: string | null;
  version: number;
  source: string;
  selection: DiagramSelection | null;
}

export type HostToProperties =
  | PropertiesStateMessage
  | { type: typeof DIAGRAM_EVENT.RESULT; id: number; version?: number; error?: string };

// --- Validação (o limite de confiança vale nos dois sentidos) ---------------------------------

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isString = (v: unknown): v is string => typeof v === 'string';
const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0;
const isStringArray = (v: unknown): v is string[] => Array.isArray(v) && v.every(isString);
const everyRecord = (v: unknown): v is Record<string, unknown>[] => Array.isArray(v) && v.every(isRecord);

const ELEMENT_KINDS: readonly string[] = Object.values(ELEMENT_KIND);

export function isElementKind(v: unknown): v is ElementKind {
  return isString(v) && ELEMENT_KINDS.includes(v);
}

function isOutlineRefEnd(v: unknown): v is OutlineRefEnd {
  return isRecord(v) && isString(v.table) && isStringArray(v.columns);
}

/** Valida o corpo de um `outline` (campos fora do contrato são descartados). */
export function parseOutline(v: unknown): DiagramOutline | null {
  if (!isRecord(v)) return null;
  const { groups, tables, enums, refs } = v;
  if (!everyRecord(groups) || !groups.every((g) => isString(g.name) && isStringArray(g.tables))) return null;
  if (
    !everyRecord(tables) ||
    !tables.every(
      (t) =>
        isString(t.name) &&
        (t.group === undefined || isString(t.group)) &&
        everyRecord(t.columns) &&
        t.columns.every((c) => isString(c.name) && isString(c.type) && (c.pk === undefined || typeof c.pk === 'boolean'))
    )
  ) {
    return null;
  }
  if (!everyRecord(enums) || !enums.every((e) => isString(e.name) && isStringArray(e.values))) return null;
  if (
    !everyRecord(refs) ||
    !refs.every((r) => isOutlineRefEnd(r.from) && isOutlineRefEnd(r.to) && isString(r.relation) && (r.name === undefined || isString(r.name)))
  ) {
    return null;
  }
  return { groups, tables, enums, refs } as unknown as DiagramOutline;
}

export function parseSelection(v: unknown): DiagramSelection | null | undefined {
  if (v === null) return null;
  if (isRecord(v) && isElementKind(v.kind) && isString(v.name)) return { kind: v.kind, name: v.name };
  return undefined;
}

export function parseStatus(v: unknown): DiagramStatus | null {
  return isRecord(v) && isCount(v.tables) && isCount(v.refs) && isCount(v.zoom)
    ? { tables: v.tables, refs: v.refs, zoom: v.zoom }
    : null;
}

function isSnapshot(v: Record<string, unknown>): boolean {
  return (
    isString(v.documentId) &&
    isCount(v.version) &&
    typeof v.saved === 'boolean' &&
    isString(v.title) &&
    isString(v.source)
  );
}

/** Valida uma mensagem recebida pelo webview. Devolve `null` para tipo desconhecido ou formato inválido. */
export function parseHostMessage(raw: unknown): HostToDiagram | null {
  if (!isRecord(raw) || !isString(raw.type)) return null;
  switch (raw.type) {
    case DIAGRAM_EVENT.INIT:
    case DIAGRAM_EVENT.UPDATE:
    case DIAGRAM_EVENT.EXTERNAL_CHANGE:
      return isSnapshot(raw) ? (raw as unknown as HostToDiagram) : null;
    case DIAGRAM_EVENT.RUN_ACTION:
      return isString(raw.id) ? { type: raw.type, id: raw.id } : null;
    case DIAGRAM_EVENT.REVEAL:
      return isElementKind(raw.kind) && isString(raw.name) ? { type: raw.type, kind: raw.kind, name: raw.name } : null;
    case DIAGRAM_EVENT.SET_ZOOM:
      return raw.value === ZOOM_FIT || isCount(raw.value) ? { type: raw.type, value: raw.value as ZoomValue } : null;
    case DIAGRAM_EVENT.RESULT:
      return typeof raw.id === 'number' ? (raw as unknown as HostToDiagram) : null;
    case DIAGRAM_EVENT.EXPORT_REQUEST:
      return typeof raw.id === 'number' && isExportImageFormat(raw.format)
        ? { type: raw.type, id: raw.id, format: raw.format }
        : null;
    default:
      return null;
  }
}
