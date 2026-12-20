/**
 * Estado do workbench (documento, seleção, viewport, UI) e tipos compartilhados.
 */

import {
  CONNECTIONS_LIMITS,
  CONNECTIONS_PANE_ID,
  DIFF_PANE_ID,
  UNTITLED_DOC_NAME,
  type BarsSub,
  type ToolsDock,
} from '../constants';
import {
  Diagnostic,
  HostTransport,
  IntrospectRequest,
  Schema,
  SceneGeometry,
  SidecarLayout,
  SnapGuide,
  ConnectionState,
  WasmApi,
  WasmSession,
  EdgeStyle,
  WorkspaceFileEntry,
  SqlDialectId,
} from '../types';
import type { SavedConnections } from '../saved-types';
import { MinimapTransform } from '../minimap';
import type { DetailConfig } from '../card-detail';
import { AgentPanelController } from '../agent-panel';
import { DbEngine } from '../connect-db';
import { ImportDialect } from '../import-sql';
import { GuideState } from '../guide';
import { TourController } from '../tour';
import type { MigrationState } from '../diff/migration';
import { DIFF_OFF, type DiffState } from '../diff/state';
import { loadPrefs, type Prefs } from './prefs-store';

/** Preferências que o modo estreito fecha à força (#252). */
export type NarrowPref = 'sidebar' | 'inspector' | 'legend' | 'minimapOpen';

export type Pt = { x: number; y: number };
export type Pane = 'files' | 'schema' | typeof CONNECTIONS_PANE_ID | 'problems' | typeof DIFF_PANE_ID;

/** Origem do documento quando veio de uma introspecção de banco (D8). Nunca guarda senha. */
export interface DocumentConnectionOrigin {
  connectionId?: string;
  label: string;
  dialect: DbEngine;
  schemas: string[];
  unsavedParams?: Omit<IntrospectRequest, 'password'>;
}
export type Drag =
  | { kind: 'edge'; last: Pt; snapshot: Snapshot; moved: boolean }
  | { kind: 'pan'; lx: number; ly: number }
  | { kind: 'cards'; start: Pt; last: Pt; base: Record<string, Pt> }
  | { kind: 'enum'; name: string; last: Pt }
  | { kind: 'group'; name: string; last: Pt }
  /** Bloco de grupo recolhido: arrasta as tabelas escondidas juntas (D4). */
  | { kind: 'block'; name: string; last: Pt }
  | { kind: 'marquee'; start: Pt; now: Pt; base: string[] }
  /** `target`: tabela (e coluna, se o ponteiro está numa linha) sob o ponteiro, destacada no canvas. */
  | { kind: 'link'; table: string; col: string; now: Pt; target?: LinkDrop | null };

/** Onde a relação em arraste cai: sem `col`, o núcleo usa a PK única do destino (#307). */
export type LinkDrop = { table: string; col?: string };

export type SelectedRef = { from_table: string; from_col: string; to_table: string; to_col: string } | null;

/** Foto do documento para desfazer/refazer. */
export interface Snapshot {
  source: string;
  positions: Record<string, Pt>;
  selection: string[];
  selectedEnum: string | null;
  selectedRef: SelectedRef;
  edges: Record<string, EdgeStyle>;
  /** Nível de detalhe dos cartões (preferência local salva no sidecar). */
  detail: DetailConfig;
  /** Grupos recolhidos (sidecar), em ordem; ausente em fotos antigas = não mexe no recolhimento. */
  collapsed?: string[];
  /** Grupos cujo recolhimento este passo mudou (em sala ao vivo, desfazer/refazer só mexe neles). */
  collapsedChanged?: string[];
  /** Blocos de grupos recolhidos selecionados. */
  selectedBlocks?: string[];
}

/** Estado mutável compartilhado por todos os controllers/views do workbench. */
export class WorkbenchState {
  root: HTMLElement;
  wb!: HTMLElement;
  transport: HostTransport;
  wasm: WasmApi | undefined;
  /** Documento analisado por versão de texto (#107/#110); ausente em hosts sem `Session`. */
  session: WasmSession | null = null;
  /** Posições mudaram no arrasto: as arestas são reroteadas uma vez por quadro, não por mousemove. */
  edgesDirty = false;

  source = '';
  savedSource = '';
  canDiscard = true;
  hostSource = '';
  documentId?: string;
  patchQueue: Promise<void> = Promise.resolve();
  patchError: Error | null = null;
  autosave = true;
  connection: ConnectionState = 'online';
  autosaveTimer?: number;
  title = UNTITLED_DOC_NAME;
  files: WorkspaceFileEntry[] = [];
  schema: Schema = { tables: [], refs: [], groups: [] };
  lastValid: Schema | null = null;
  diags: Diagnostic[] = [];
  enums: string[] = [];
  scene: SceneGeometry | null = null;
  positions: Record<string, Pt> = {};
  extraLayout: Partial<SidecarLayout> = {};
  undoStack: Snapshot[] = [];
  redoStack: Snapshot[] = [];
  edges: Record<string, EdgeStyle> = {};
  dragStartPositions: Record<string, Pt> | null = null;
  /** Último nível de detalhe enviado à `Session` (JSON), para só reenviar quando mudar. */
  detailKey = '{}';
  /** Últimos grupos recolhidos enviados à `Session` (JSON), para só reenviar quando mudar. */
  collapsedKey = '[]';
  /** Coluna cujo botão de mover recebe o foco quando o inspector for redesenhado. */
  focusColMove: { column: string; up: boolean } | null = null;
  /** Instante (ms) do último menu de contexto aberto pelo teclado. */
  contextMenuKeyAt = Number.NEGATIVE_INFINITY;

  selection: string[] = [];
  /** Blocos selecionados (nomes de grupos recolhidos); nunca há tabela escondida em `selection`. */
  selectedBlocks: string[] = [];
  selectedEnum: string | null = null;
  selectedRef: SelectedRef = null;
  top: string | null = null;
  tool: 'select' | 'hand' = 'select';
  space = false;
  zoom = 1;
  pan: Pt = { x: 60, y: 60 };
  drag: Drag | null = null;
  gridSnap = false;
  snapGuides: SnapGuide[] = [];
  needsFit = true;
  viewport: Pt | null = null;

  prefs: Prefs = loadPrefs();
  /** Modo estreito (#252): painéis por cima do diagrama, Legenda e Minimapa fechados. */
  narrow = false;
  /** Valores de antes do modo estreito: voltam ao sair dele e são os que `savePrefs` grava. */
  narrowSaved: Pick<Prefs, NarrowPref> | null = null;
  pane: Pane = 'schema';
  editorOpen = false;
  paletteOpen = false;
  quickSearchOpen = false;
  shortcutsOpen = false;
  whatsNewOpen = false;
  tour: TourController | null = null;
  guideChecked = false;
  /** Primeira abertura já avaliada para o auto-open de `sample.dbml`. */
  sampleChecked = false;
  /** `true` enquanto o usuário visualiza o `example.dbml` virtual em memória (nunca grava no host). */
  virtualSample = false;
  guideState: GuideState = { onboardingDone: false, lastSeenVersion: null };
  readonly autoGuide: boolean;
  paletteQuery = '';
  paletteIdx = 0;
  quickSearchQuery = '';
  quickSearchIdx = 0;
  focusMode = false;
  focusDepth: 1 | 2 = 1;
  /** Modo Comparar: base = git HEAD do arquivo aberto ou o catálogo de um banco. */
  diff: DiffState = DIFF_OFF;
  /** Texto do documento contra o qual `diff` foi calculado. */
  diffHead = '';
  /** Descarta respostas atrasadas de um pedido de base já substituído ou cancelado. */
  diffSeq = 0;
  diffPrevPane: Exclude<Pane, typeof DIFF_PANE_ID> = 'schema';
  /** Preview da migração aberto no painel do modo Comparar. */
  migration: MigrationState | null = null;
  /** Abre a migração assim que a comparação em curso terminar. */
  migrationPending = false;
  migrationDialect: SqlDialectId = 'postgres';
  diffGhostPositions: Record<string, Pt> = {};
  highlightedColumn: [string, string] | null = null;
  minimapXform: MinimapTransform | null = null;
  minimapVpRect: { x: number; y: number; w: number; h: number } | null = null;
  minimapDrag: { grabX: number; grabY: number } | null = null;
  connectEngine: DbEngine = 'postgres';
  /** Diálogo "Conectar ao banco" aberto, para a ação de revelar a senha da command palette. */
  connectDialog: { bg: HTMLElement; togglePassword: () => void } | null = null;
  importDialect: ImportDialect = 'postgres';
  focusCol: [string, string] | null = null;
  openCol: string | null = null;
  openColTable: string | null = null;
  schemaFilterOpen = false;
  schemaFilter = '';
  pendingNew: string | null = null;
  pendingPos: Pt | null = null;
  junctionDraft: { left: string; right: string; name: string } | null = null;
  /** Seletor de destino da FK aberto no inspetor (#239). */
  fkPick: { table: string; col: string; candidates: string[] } | null = null;
  sessionTimer: number | null = null;
  collapsed = new Set<string>();
  /** Efeitos em curso sobre elementos que o render recria: reaplicados com atraso negativo (retomam do ponto). */
  fx: Array<{ sel: string; cls: string; t0: number; dur: number }> = [];
  /** Cartões excluídos que ainda estão sumindo. */
  ghosts: Array<{ node: HTMLElement; t0: number }> = [];
  shown = new WeakMap<HTMLElement, boolean>();
  tweenRaf: number | null = null;
  toastTimer = 0;
  toastActionHandler: (() => void) | null = null;
  toastHoveredOrFocused = false;
  toastRemainingMs = 0;
  toastDeadline = 0;
  /** Estado do painel Conexões (ticket 08/14/20). Nunca guarda senhas. */
  connectionsData: SavedConnections = { version: CONNECTIONS_LIMITS.SCHEMA_VERSION, groups: [], connections: [] };
  connectionsLoaded = false;
  connectionsLoading = false;
  connectionsError: { message: string; code?: string } | null = null;
  keychainAvailable = true;
  connectionsSearchOpen = false;
  connectionsSearch = '';
  connectionsSelectedKey: string | null = null;
  connectionsInlineEdit: {
    kind: 'connection' | 'group';
    id: string;
    draft: string;
    original: string;
  } | null = null;
  connectionsNewGroupOpen = false;
  connectionsWeakTlsConfirmId: string | null = null;
  connectionsDraggingId: string | null = null;
  docOrigin: DocumentConnectionOrigin | null = null;
  /** Estado do último render, para animar só o que mudou. */
  seen: { title: string; tables: Set<string>; edges: Set<string>; sel: Set<string>; insp: string; pane: string } | null = null;
  edKey = '';
  menuSub = 'Arquivo';
  /** Submenu Exibir → Aparência (layout das barras) aberto e o seu submenu de terceiro nível. */
  menuBars = false;
  menuBarsSub: BarsSub | '' = '';
  /** Arrasto da alça da ilha de ferramentas em andamento (prévia e borda candidata). */
  toolsDrag: { startX: number; startY: number; active: boolean; target: ToolsDock } | null = null;
  /** Ilha aberta temporariamente apesar do recolhimento automático (não vira preferência). */
  toolsTempExpanded = false;
  saveTimer: number | null = null;
  raf: number | null = null;
  /** Cancela todos os listeners globais (window) no `destroy()`. */
  readonly abort = new AbortController();
  destroyed = false;
  /** Regiões pendentes para o próximo quadro (`Dirty.*`). */
  dirtyMask = 0;
  announcedSelection = '';
  /** O Wasm sofreu um trap: aguarda reinstanciação ou recarga da página. */
  engineFailed = false;
  wasmRecoveryCount = 0;
  wasmRecovering = false;
  styleEl: HTMLStyleElement | null = null;
  resizeObserver: ResizeObserver | null = null;

  els: Record<string, HTMLElement> = {};
  acpPanel!: AgentPanelController;

  lastMouse: Pt = { x: 0, y: 0 };

  constructor(root: HTMLElement, transport: HostTransport, wasm: WasmApi | undefined, autoGuide: boolean) {
    this.root = root;
    this.transport = transport;
    this.wasm = wasm;
    this.autoGuide = autoGuide;
  }
}
