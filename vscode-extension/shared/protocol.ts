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
export const WEBVIEW_CODICONS_BUNDLED = true;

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
  /** Sala ao vivo: cursor (mundo), seleção, arraste e viewport locais, com throttle no webview. */
  PRESENCE: 'presence',
  /** Sala ao vivo: o usuário mexeu na câmera e saiu do modo Seguir. */
  FOLLOW_STOPPED: 'follow_stopped',
  /** Põe `text` na área de transferência do sistema (ação vinda da paleta/menu); com `id`, o host confirma com `result`. */
  CLIPBOARD_WRITE: 'clipboard_write',
  /** Pede o texto da área de transferência do sistema; o host responde com `clipboard_text` de mesmo `id`. */
  CLIPBOARD_READ: 'clipboard_read',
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
  /** Sala ao vivo: papel local, trava de Viewer, participantes (cursores, seleção, viewport) e quem seguir. */
  COLLAB_STATE: 'collab_state',
  /** Sala ao vivo: posições de tabelas vindas de outros participantes (só o sidecar muda). */
  COLLAB_LAYOUT: 'collab_layout',
  /** Resposta a um `clipboard_read`: o texto da área de transferência do sistema. */
  CLIPBOARD_TEXT: 'clipboard_text',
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
  TOGGLE_LINEAGE: 'ToggleLineage',
  ZOOM_OUT: 'ZoomOut',
  ZOOM_IN: 'ZoomIn',
  ZOOM_FIT: 'ZoomFit',
  ZOOM_TO_SELECTION: 'ZoomToSelection',
  // Edição básica: área de transferência, seleção, renomear/desagrupar e o menu do botão direito.
  COPY: 'Copy',
  CUT: 'Cut',
  PASTE: 'Paste',
  DUPLICATE: 'Duplicate',
  SELECT_ALL: 'SelectAll',
  RENAME_SELECTION: 'RenameSelection',
  UNGROUP_SELECTION: 'UngroupSelection',
  // Alinhar e distribuir as tabelas selecionadas.
  ALIGN_LEFT: 'AlignLeft',
  ALIGN_CENTER_X: 'AlignCenterX',
  ALIGN_RIGHT: 'AlignRight',
  ALIGN_TOP: 'AlignTop',
  ALIGN_CENTER_Y: 'AlignCenterY',
  ALIGN_BOTTOM: 'AlignBottom',
  DISTRIBUTE_X: 'DistributeX',
  DISTRIBUTE_Y: 'DistributeY',
  // Nível de detalhe dos cartões (preferência local, no sidecar).
  TOGGLE_CARD_DETAIL: 'ToggleCardDetail',
  TOGGLE_ALL_CARD_DETAIL: 'ToggleAllCardDetail',
  // Recolher e expandir grupos de tabelas (estado no sidecar, nunca no DBML).
  TOGGLE_GROUP_COLLAPSE: 'ToggleGroupCollapse',
  COLLAPSE_ALL_GROUPS: 'CollapseAllGroups',
  EXPAND_ALL_GROUPS: 'ExpandAllGroups',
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

// --- Sala ao vivo (ADR 0013) ------------------------------------------------------------------

export const COLLAB_ROLE = {
  HOST: 'host',
  EDITOR: 'editor',
  VIEWER: 'viewer',
} as const;
export type CollabRole = (typeof COLLAB_ROLE)[keyof typeof COLLAB_ROLE];

/** Ponto em coordenadas de mundo do diagrama. */
export interface CollabPoint {
  x: number;
  y: number;
}
/** Câmera no formato do protocolo de sala (`tela = mundo * zoom + pan`). */
export interface CollabViewport {
  pan_x: number;
  pan_y: number;
  zoom: number;
}
/** Participante remoto como o webview o desenha. */
export interface CollabPeerView {
  id: string;
  name: string;
  /** `#rrggbb` da paleta do protocolo. */
  color: string;
  role: CollabRole;
  cursor?: CollabPoint;
  selected?: string;
  dragging?: string;
  viewport?: CollabViewport;
}
export interface CollabStateBody {
  /** `false` quando o documento saiu da sala (o webview limpa a presença e destrava). */
  active: boolean;
  role: CollabRole | null;
  /** Viewer: sem arrastes nem edições; pan/zoom e Seguir continuam. */
  readOnly: boolean;
  /** Participante seguido (modo Seguir), ou `null`. */
  following: string | null;
  peers: CollabPeerView[];
}
export interface CollabLayoutBody {
  tables: Record<string, CollabPoint>;
  detail?: Record<string, unknown> | null;
  /** `groups` da sala (`{ nome: { color?, collapsed? } }`); ausente = sem novidade. */
  groups?: Record<string, unknown>;
}
export interface PresenceBody {
  cursor: CollabPoint | null;
  selected: string | null;
  dragging: string | null;
  viewport: CollabViewport | null;
}

/** Cor aceita do protocolo (evita CSS arbitrário vindo da rede). */
export const COLLAB_COLOR_RE = /^#[0-9a-fA-F]{6}$/;
const COLLAB_ROLES: readonly string[] = Object.values(COLLAB_ROLE);
const isFiniteNum = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

export function isCollabRole(v: unknown): v is CollabRole {
  return typeof v === 'string' && COLLAB_ROLES.includes(v);
}

/** Ponto finito; `null` para qualquer coisa fora disso (NaN, Infinity, string...). */
export function parseCollabPoint(v: unknown): CollabPoint | null {
  return typeof v === 'object' && v !== null && isFiniteNum((v as CollabPoint).x) && isFiniteNum((v as CollabPoint).y)
    ? { x: (v as CollabPoint).x, y: (v as CollabPoint).y }
    : null;
}

/** Viewport finito com zoom positivo; `null` caso contrário. */
export function parseCollabViewport(v: unknown): CollabViewport | null {
  if (typeof v !== 'object' || v === null) return null;
  const { pan_x, pan_y, zoom } = v as CollabViewport;
  return isFiniteNum(pan_x) && isFiniteNum(pan_y) && isFiniteNum(zoom) && zoom > 0 ? { pan_x, pan_y, zoom } : null;
}

function parsePeerView(v: unknown): CollabPeerView | null {
  if (typeof v !== 'object' || v === null) return null;
  const raw = v as Record<string, unknown>;
  if (typeof raw.id !== 'string' || typeof raw.name !== 'string' || !isCollabRole(raw.role)) return null;
  if (typeof raw.color !== 'string' || !COLLAB_COLOR_RE.test(raw.color)) return null;
  const peer: CollabPeerView = { id: raw.id, name: raw.name, color: raw.color, role: raw.role };
  const cursor = parseCollabPoint(raw.cursor);
  if (cursor) peer.cursor = cursor;
  const viewport = parseCollabViewport(raw.viewport);
  if (viewport) peer.viewport = viewport;
  if (typeof raw.selected === 'string') peer.selected = raw.selected;
  if (typeof raw.dragging === 'string') peer.dragging = raw.dragging;
  return peer;
}

/** Valida o corpo de um `collab_state`; peers malformados são descartados (não derrubam a mensagem). */
export function parseCollabState(v: unknown): CollabStateBody | null {
  if (typeof v !== 'object' || v === null) return null;
  const raw = v as Record<string, unknown>;
  if (typeof raw.active !== 'boolean' || typeof raw.readOnly !== 'boolean' || !Array.isArray(raw.peers)) return null;
  if (raw.role !== null && !isCollabRole(raw.role)) return null;
  if (raw.following !== null && typeof raw.following !== 'string') return null;
  const peers = raw.peers.map(parsePeerView).filter((p): p is CollabPeerView => p !== null);
  return { active: raw.active, role: raw.role as CollabRole | null, readOnly: raw.readOnly, following: raw.following as string | null, peers };
}

/** Valida um `collab_layout`; posições não finitas são descartadas. */
export function parseCollabLayout(v: unknown): CollabLayoutBody | null {
  if (typeof v !== 'object' || v === null) return null;
  const tables = (v as Record<string, unknown>).tables;
  if (typeof tables !== 'object' || tables === null || Array.isArray(tables)) return null;
  const out: Record<string, CollabPoint> = {};
  for (const [name, pos] of Object.entries(tables)) {
    const point = parseCollabPoint(pos);
    if (point) out[name] = point;
  }
  const raw = v as Record<string, unknown>;
  const detail = raw.detail === null ? null : isRecord(raw.detail) ? raw.detail : undefined;
  const groups = isRecord(raw.groups) ? raw.groups : undefined;
  return {
    tables: out,
    ...(detail === undefined ? {} : { detail }),
    ...(groups === undefined ? {} : { groups }),
  };
}

const optionalString = (v: unknown): string | null | undefined => (v === null || v === undefined ? null : typeof v === 'string' ? v : undefined);

/** Valida um `presence` do webview; coordenadas não finitas invalidam a mensagem. */
export function parsePresence(v: unknown): PresenceBody | null {
  if (typeof v !== 'object' || v === null) return null;
  const raw = v as Record<string, unknown>;
  const cursor = raw.cursor === null || raw.cursor === undefined ? null : parseCollabPoint(raw.cursor);
  if (raw.cursor !== null && raw.cursor !== undefined && !cursor) return null;
  const viewport = raw.viewport === null || raw.viewport === undefined ? null : parseCollabViewport(raw.viewport);
  if (raw.viewport !== null && raw.viewport !== undefined && !viewport) return null;
  const selected = optionalString(raw.selected);
  const dragging = optionalString(raw.dragging);
  if (selected === undefined || dragging === undefined) return null;
  return { cursor, selected, dragging, viewport };
}

// --- Webview -> host -------------------------------------------------------------------------

interface WithId {
  /** Quando presente, o host confirma com `result` de mesmo `id`. */
  id?: number;
}

export type DiagramToHost =
  | ({ command: typeof DIAGRAM_COMMAND.READY } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.APPLY_PATCH; base_version: number; patch: PatchMessage } & WithId)
  | ({
      command: typeof DIAGRAM_COMMAND.SAVE_LAYOUT;
      layout: Record<string, unknown>;
      /** Chaves de `tables` que o usuário moveu (arraste/auto-layout); a sala ao vivo publica só estas. */
      moved?: string[];
    } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.DIAGNOSTICS; diagnostics: DiagnosticMessage[] } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.OUTLINE } & DiagramOutline & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.SELECTION_CHANGED; selection: DiagramSelection | null } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.STATUS } & DiagramStatus & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.EXPORT_FILE; filename: string; content: string; isBinary: boolean } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.EXPORT_DATA } & ExportDataBody & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.IMPORT_SQL } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.NEW_TABLE } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.PRESENCE } & PresenceBody & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.FOLLOW_STOPPED } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.CLIPBOARD_WRITE; text: string } & WithId)
  | ({ command: typeof DIAGRAM_COMMAND.CLIPBOARD_READ } & WithId);

// --- Host -> webview -------------------------------------------------------------------------

export type HostToDiagram =
  | ({ type: typeof DIAGRAM_EVENT.INIT } & DocumentSnapshot)
  | ({ type: typeof DIAGRAM_EVENT.UPDATE } & DocumentSnapshot)
  | ({ type: typeof DIAGRAM_EVENT.EXTERNAL_CHANGE } & Omit<DocumentSnapshot, 'layout'>)
  | { type: typeof DIAGRAM_EVENT.RUN_ACTION; id: string }
  | { type: typeof DIAGRAM_EVENT.REVEAL; kind: ElementKind; name: string }
  | { type: typeof DIAGRAM_EVENT.SET_ZOOM; value: ZoomValue }
  | { type: typeof DIAGRAM_EVENT.RESULT; id: number; version?: number; error?: string }
  | { type: typeof DIAGRAM_EVENT.EXPORT_REQUEST; id: number; format: ExportImageFormat }
  | ({ type: typeof DIAGRAM_EVENT.COLLAB_STATE } & CollabStateBody)
  | ({ type: typeof DIAGRAM_EVENT.COLLAB_LAYOUT } & CollabLayoutBody)
  | { type: typeof DIAGRAM_EVENT.CLIPBOARD_TEXT; id: number; text: string };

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
    case DIAGRAM_EVENT.COLLAB_STATE: {
      const body = parseCollabState(raw);
      return body ? { type: raw.type, ...body } : null;
    }
    case DIAGRAM_EVENT.CLIPBOARD_TEXT:
      return typeof raw.id === 'number' && isString(raw.text) ? { type: raw.type, id: raw.id, text: raw.text } : null;
    case DIAGRAM_EVENT.COLLAB_LAYOUT: {
      const body = parseCollabLayout(raw);
      return body ? { type: raw.type, ...body } : null;
    }
    default:
      return null;
  }
}
