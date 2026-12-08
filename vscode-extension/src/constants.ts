/**
 * Constantes compartilhadas da extensão VS Code (sem strings/números mágicos em TS ou HTML).
 */

import { DIAGRAM_COMMAND, DIAGRAM_EVENT, DIAGRAM_PLACEHOLDER_CLASS, DIAGRAM_ROOT_ID, ZOOM_FIT, type ZoomValue } from '../shared/protocol.js';
import type { TlsMode } from './introspect.js';

export const CSP_NONCE_BYTES = 16;
export const HEX_RADIX = 16;
export const HEX_PAD_LEN = 2;
export const HEX_PAD_CHAR = '0';

export const WEBVIEW_HTML_LANG = 'pt-BR';
export const WEBVIEW_TITLE = 'DB Modeling';
export const WEBVIEW_APP_ROOT_ID = DIAGRAM_ROOT_ID;
export const WEBVIEW_BG_COLOR = '#0a0b0c';
export const WEBVIEW_DIST_DIR = 'dist';
export const WEBVIEW_WASM_BUNDLE = 'dbml-wasm.bundle.js';
export const WEBVIEW_CANVAS_BUNDLE = 'canvas-web.js';
export const WEBVIEW_DIAGRAM_BUNDLE = 'diagram.js';
/** Codicons locais (CSP `font-src` com `cspSource`); o esbuild copia `codicon.css` + `codicon.ttf` para `dist/`. */
export const WEBVIEW_CODICON_STYLE = 'codicon.css';
/**
 * TODO(ticket 05): ligar (`true`) quando `@vscode/codicons` estiver em `devDependencies` e o esbuild
 * conseguir copiá-lo. Enquanto `false`, o HTML não referencia um CSS que não existe em `dist/`.
 */
export const WEBVIEW_CODICONS_BUNDLED = false;
/** CSS base do webview novo: só variáveis `--vscode-*` (ADR 0012, D4). */
export const WEBVIEW_PLACEHOLDER_PADDING_PX = 16;
export const WEBVIEW_DIAGRAM_BASE_CSS = [
  `html, body, #${WEBVIEW_APP_ROOT_ID} { margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; }`,
  'body { background: var(--vscode-editor-background); color: var(--vscode-foreground);',
  'font-family: var(--vscode-font-family); font-size: var(--vscode-font-size); }',
  `.${DIAGRAM_PLACEHOLDER_CLASS} { padding: ${WEBVIEW_PLACEHOLDER_PADDING_PX}px; color: var(--vscode-descriptionForeground); }`,
].join(' ');

/**
 * Transição (design D9): qual HTML o editor customizado usa. O ticket 12 remove o modo `LEGACY`
 * e esta constante. Interna de propósito: não existe setting público para o workbench antigo.
 */
export const WEBVIEW_HTML_MODE = {
  LEGACY: 'legacy',
  NATIVE: 'native',
} as const;
export type WebviewHtmlMode = (typeof WEBVIEW_HTML_MODE)[keyof typeof WEBVIEW_HTML_MODE];
export const ACTIVE_WEBVIEW_HTML_MODE: WebviewHtmlMode = WEBVIEW_HTML_MODE.LEGACY;

/** Nome da `DiagnosticCollection` do DBML (Problems). */
export const DIAGNOSTIC_COLLECTION_NAME = 'dbmodeling';

/** Comandos da extensão e do VS Code usados pelo texto lado a lado e pela status bar. */
export const COMMAND_ID = {
  OPEN_WORKBENCH: 'dbmodeling.openWorkbench',
  OPEN_TEXT_BESIDE: 'dbmodeling.openTextBeside',
  SET_ZOOM: 'dbmodeling.setZoom',
  /** Comando nativo do VS Code que abre o painel Problems. */
  SHOW_PROBLEMS: 'workbench.actions.view.problems',
  OPEN_WITH: 'vscode.openWith',
} as const;

/** Editor de texto padrão do VS Code (`vscode.openWith` com este id abre o `.dbml` como texto). */
export const DEFAULT_TEXT_EDITOR_ID = 'default';

/** Status bar: prioridades (maior = mais à esquerda). O atalho e a validade nunca aparecem juntos. */
export const STATUS_BAR_PRIORITY = {
  LAUNCHER: 100,
  VALIDITY: 100,
  COUNTS: 99,
  ZOOM: 98,
} as const;

/** Textos da status bar (pt-BR). */
export const STATUS_BAR_TEXT = {
  LAUNCHER: '$(database) DB Modeling',
  LAUNCHER_TOOLTIP: 'Abrir DB Modeling',
  VALID: '$(check) Modelo válido',
  VALID_TOOLTIP: 'Nenhum erro no DBML. Abrir o painel Problems',
  invalid: (errors: number) => `$(error) ${errors}`,
  invalidTooltip: (errors: number) => `${errors} erro(s) no DBML. Abrir o painel Problems`,
  counts: (tables: number, refs: number) => `${tables} tabelas · ${refs} refs`,
  COUNTS_TOOLTIP: 'Tabelas e relações do diagrama',
  zoom: (percent: number) => `Zoom ${percent}%`,
  ZOOM_TOOLTIP: 'Escolher o zoom do diagrama',
} as const;

/** `status.zoom` e `set_zoom.value` são fatores de escala (1 = 100%). */
export const ZOOM_PERCENT_FACTOR = 100;
export const ZOOM_PRESET_PERCENTS: readonly number[] = [50, 75, 100, 150];
export const ZOOM_PICK_PLACEHOLDER = 'Zoom do diagrama';
export const ZOOM_FIT_LABEL = 'Ajustar';
export const ZOOM_PICK_ITEMS: ReadonlyArray<{ label: string; value: ZoomValue }> = [
  ...ZOOM_PRESET_PERCENTS.map((percent) => ({ label: `${percent}%`, value: percent / ZOOM_PERCENT_FACTOR })),
  { label: ZOOM_FIT_LABEL, value: ZOOM_FIT },
];

/** Canal de saída onde o host registra mensagens descartadas e outros avisos. */
export const OUTPUT_CHANNEL_NAME = 'DB Modeling';
/** Separa o id do documento do contador na identificação de cada editor aberto. */
export const EDITOR_ID_SEPARATOR = '#';
/** Comandos que mexem no documento/sidecar: executam em fila, na ordem de chegada. */
export const SERIALIZED_COMMANDS: readonly string[] = [
  DIAGRAM_COMMAND.APPLY_PATCH,
  'save_document',
  DIAGRAM_COMMAND.SAVE_LAYOUT,
];
/** Comandos que, com `id`, recebem um `result` de confirmação. */
export const ACKNOWLEDGED_COMMANDS: readonly string[] = [
  DIAGRAM_COMMAND.APPLY_PATCH,
  'save_document',
  DIAGRAM_COMMAND.SAVE_LAYOUT,
  'open_file',
  'check_cli',
  DIAGRAM_COMMAND.EXPORT_FILE,
];

export const DELTA_OVERHEAD_BYTES = 24;
export const DELTA_SIZE_RATIO = 0.5;
export const TEXT_CHANGE_DEBOUNCE_MS = 80;
export const MAX_SESSION_SELECTION = 500;
export const MAX_GUIDE_VERSION_LEN = 32;

export const GLOBAL_STATE_KEY = {
  ONBOARDING_DONE: 'dbmodeling.onboardingDone',
  LAST_SEEN_VERSION: 'dbmodeling.lastSeenVersion',
} as const;

export const WEBVIEW_COMMAND = {
  SAVE_GUIDE_STATE: 'save_guide_state',
  GIT_BASE: 'git_base',
  ACP_COMMAND: 'acp_command',
} as const;

export const WEBVIEW_OUTBOUND_TYPE = {
  UPDATE: DIAGRAM_EVENT.UPDATE,
  DELTA: 'delta',
  RESULT: DIAGRAM_EVENT.RESULT,
  WORKSPACE_FILES: 'workspace_files',
  GIT_BASE_RESULT: 'git_base_result',
  ACP_EVENT: 'acp_event',
} as const;

/** Constantes do host ACP (Agent Client Protocol) na extensão VS Code. */
export const ACP_CLIENT_NAME = 'db-modeling-vscode';
export const ACP_LAYOUT_SIDECAR_SUFFIX = '.layout.json';
export const ACP_MAX_FS_BYTES = 4 * 1024 * 1024;
export const ACP_REGISTRY_URL = 'https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json';
export const ACP_REGISTRY_FALLBACK_URL =
  'https://github.com/agentclientprotocol/registry/releases/latest/download/registry.json';
/** Versão anunciada em `clientInfo` no `initialize` do ACP. */
export const ACP_CLIENT_VERSION = '0.4.3';
export const ACP_PERMISSION_ID_PREFIX = 'perm-';
export const ACP_DEFAULT_STOP_REASON = 'end_turn';
export const ACP_REGISTRY_SOURCE = 'registry';
export const ACP_HOST_ERROR = {
  NO_COMMAND: 'No ACP agent command configured.',
  DISCONNECTED: 'ACP session is disconnected.',
  DEFAULT_PERMISSION_TITLE: 'Agent permission request',
  fileTooLarge: (max: number) => `File exceeds maximum allowed size (${max} bytes)`,
} as const;
export const ACP_WEB_UNAVAILABLE_REASON =
  'ACP agents require a local Node.js VS Code extension host and are not available in web workspaces.';

/** Modo Comparar: leitura do arquivo no `HEAD` do git (mesmos códigos de erro da CLI `dbml run`). */
export const GIT_PROGRAM = 'git';
export const GIT_TIMEOUT_MS = 10_000;
export const GIT_MAX_BUFFER_BYTES = 64 * 1024 * 1024;
/** Evita que a leitura grave no índice do repositório do usuário. */
export const GIT_ENV_OPTIONAL_LOCKS = 'GIT_OPTIONAL_LOCKS';
export const GIT_ENV_OPTIONAL_LOCKS_OFF = '0';

export const GIT_BASE_ERROR = {
  GIT_UNAVAILABLE: 'git_unavailable',
  NOT_A_REPO: 'not_a_repo',
  NO_COMMITS: 'no_commits',
  UNTRACKED: 'untracked',
  NOT_UTF8: 'not_utf8',
  OTHER: 'other',
} as const;

export type GitBaseErrorCode = (typeof GIT_BASE_ERROR)[keyof typeof GIT_BASE_ERROR];

/** Ids das views do container `dbmodeling-sidebar` (iguais aos de `package.json`). */
export const VIEW_ID = {
  SCHEMA: 'dbmodeling.schemaView',
  RELATIONSHIPS: 'dbmodeling.relationshipsView',
  /** Antiga "Esquemas DBML": o id foi mantido para preservar o estado salvo pelo VS Code. */
  FILES: 'dbmodeling.workspaceView',
} as const;

/** Comandos das views nativas. */
export const TREE_COMMAND = {
  NEW_TABLE: 'dbmodeling.newTable',
  FILTER_SCHEMA: 'dbmodeling.filterSchema',
} as const;

/** Comandos internos do VS Code usados pelas views. */
export const BUILTIN_COMMAND = {
  SET_CONTEXT: 'setContext',
  /** Abre o filtro (find widget) da árvore que está com o foco. */
  LIST_FIND: 'list.find',
  focusView: (viewId: string) => `${viewId}.focus`,
} as const;

/** Context keys do workbench (usadas em `when` do `package.json`). */
export const CONTEXT_KEY = {
  DIAGRAM_ACTIVE: 'dbmodeling.diagramActive',
} as const;

/** Id da ação do canvas disparada por "Nova tabela" (`run_action`). */
export const ACTION_ID = {
  NEW_TABLE: 'NewTable',
} as const;

/** Nós das árvores Schema e Relationships. */
export const TREE_NODE_KIND = {
  GROUP: 'group',
  TABLE: 'table',
  ENUMS_FOLDER: 'enums',
  ENUM: 'enum',
  REF: 'ref',
} as const;
export type TreeNodeKind = (typeof TREE_NODE_KIND)[keyof typeof TREE_NODE_KIND];

/** Separador dos ids de nó (`<tipo>:<nome>`); o id estável mantém o estado expandido entre atualizações. */
export const TREE_NODE_ID_SEPARATOR = ':';
export const ENUMS_FOLDER_LABEL = 'Enums';
export const REF_ARROW = '→';
export const REF_END_SEPARATOR = '.';
export const REF_COLUMNS_JOIN = ', ';

/** Ícones (codicons) dos nós das árvores. */
export const TREE_ICON = {
  [TREE_NODE_KIND.GROUP]: 'symbol-namespace',
  [TREE_NODE_KIND.TABLE]: 'table',
  [TREE_NODE_KIND.ENUMS_FOLDER]: 'symbol-enum',
  [TREE_NODE_KIND.ENUM]: 'symbol-enum-member',
  [TREE_NODE_KIND.REF]: 'references',
} as const;

export const TLS_MODE = {
  AUTO: 'auto',
  VERIFY: 'verify',
  REQUIRE: 'require',
  DISABLE: 'disable',
} as const satisfies Record<string, TlsMode>;

export const TLS_MODES: readonly TlsMode[] = [
  TLS_MODE.AUTO,
  TLS_MODE.VERIFY,
  TLS_MODE.REQUIRE,
  TLS_MODE.DISABLE,
];

export const TLS_QUERY_PARAM = {
  PG_VERIFY: 'sslmode=verify-full',
  PG_REQUIRE: 'sslmode=require',
  PG_DISABLE: 'sslmode=disable',
  MYSQL_VERIFY: 'ssl-mode=VERIFY_IDENTITY',
  MYSQL_REQUIRE: 'ssl-mode=REQUIRED',
  MYSQL_DISABLE: 'ssl-mode=DISABLED',
  SQLSERVER_VERIFY: 'encrypt=true',
  SQLSERVER_REQUIRE: 'encrypt=true&trustServerCertificate=true',
  SQLSERVER_DISABLE: 'encrypt=false',
  SQLSERVER_TRUST_CERT: 'trustServerCertificate=true',
} as const;
