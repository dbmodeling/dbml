/**
 * Constantes compartilhadas do canvas-web (sem strings/números mágicos em TS ou HTML).
 */

import { COLLAB_LIMITS as COLLAB_PROTOCOL_LIMITS, COLLAB_RTC as COLLAB_PROTOCOL_RTC } from '../../collab-protocol/src/index';

import type { ConnectionUrlErrorCode, TlsMode } from './types';

export const APP_ROOT_ID = 'app';
export const LOCAL_SESSION_PREFIX = 'dbmodeling.session:';
export const MAX_LOCAL_SESSIONS = 50;
export const MAX_WASM_RECOVERY_ATTEMPTS = 3;

/** Ações DOM dos controles diretos de nível de detalhe (statusbar e inspector). */
export const DETAIL_UI_ACT = {
  SET_DIAGRAM: 'set-diagram-detail',
  SET_TABLE: 'set-table-detail',
  RESET_TABLE: 'reset-table-detail',
} as const;

/** Eixos e estilo das linhas-guia temporárias de alinhamento (espelha `layout::GuideAxis`). */
export const SNAP_AXIS = {
  VERTICAL: 'vertical',
  HORIZONTAL: 'horizontal',
} as const;

export const SNAP_GUIDE_STYLE = {
  MIN_ZOOM: 0.25,
  STROKE_PX: 1.2,
  DASH_ON_PX: 4,
  DASH_OFF_PX: 3,
} as const;

export const TLS_MODE = {
  AUTO: 'auto',
  VERIFY: 'verify',
  REQUIRE: 'require',
  DISABLE: 'disable',
} as const satisfies Record<string, TlsMode>;

export const TLS_ROW_ID = 'tls';
export const TLS_TOGGLE_ID = 'db-tls-toggle';
export const TLS_VERIFY_ID = 'db-tls-verify';
export const TLS_VERIFY_WRAP_ID = 'db-tls-verify-wrap';
export const TLS_FIELD_LABEL = 'SSL / TLS';

/** Linhas (rótulo + controle) que só valem para bancos de rede; Host+Porta e Usuário+Senha dividem uma linha. */
export const CONNECT_NETWORK_ROW_IDS = [
  'host',
  'database',
  'user',
  'schemas',
  TLS_ROW_ID,
] as const;

/** Banco ainda sem introspector: aparece desabilitado no dropdown. */
export const ENGINE_COMING_SOON = 'oracle';
export const ENGINE_COMING_SOON_LABEL = 'Oracle';

/** Marcador que substitui a senha na connection string exibida (mesma convenção de `mask_url`). */
export const PASSWORD_MASK = '***';

/** Espera após a última tecla no campo Connection string antes de reinterpretá-la. */
export const URL_PARSE_DEBOUNCE_MS = 150;
/** O texto colado só chega ao campo depois do evento `paste`; esta espera deixa o navegador inseri-lo. */
export const URL_PASTE_SETTLE_MS = 0;
/** Tempo em que o botão Copiar mostra "Copiado". */
export const COPY_FEEDBACK_MS = 1600;

/** Quem editou por último: decide o sentido da sincronia e evita laço entre campos e string. */
export const EDIT_ORIGIN = {
  FIELD: 'field',
  STRING: 'string',
} as const;

export const CONNECT_URL_ERROR = {
  EMPTY: 'empty',
  UNKNOWN_SCHEME: 'unknown_scheme',
  UNSUPPORTED_ENGINE: 'unsupported_engine',
  MALFORMED: 'malformed',
  MISSING_HOST: 'missing_host',
  INVALID_PORT: 'invalid_port',
} as const satisfies Record<string, ConnectionUrlErrorCode>;

/** Esquema escrito na connection string montada para cada banco (SQLite usa o caminho puro). */
export const ENGINE_SCHEME = {
  postgres: 'postgres',
  mysql: 'mysql',
  sqlserver: 'sqlserver',
} as const;

/**
 * Query de TLS por banco e modo, igual a `ConnectionParams::tls_query` (crates/db-introspect).
 * Modo `auto` não escreve nada, salvo o SQL Server com "confiar no certificado".
 */
export const TLS_QUERY = {
  postgres: { verify: 'sslmode=verify-full', require: 'sslmode=require', disable: 'sslmode=disable' },
  mysql: { verify: 'ssl-mode=VERIFY_IDENTITY', require: 'ssl-mode=REQUIRED', disable: 'ssl-mode=DISABLED' },
  sqlserver: {
    verify: 'encrypt=true',
    require: 'encrypt=true&trustServerCertificate=true',
    disable: 'encrypt=false',
  },
} as const;
export const SQLSERVER_TRUST_QUERY = 'trustServerCertificate=true';

/** IDs e atributos dos controles novos do diálogo "Conectar ao banco". */
export const CONNECT_DIALOG = {
  ENGINE_TRIGGER_ID: 'db-engine',
  ENGINE_LABEL_ID: 'db-engine-label',
  ENGINE_VALUE_ID: 'db-engine-value',
  URL_COPY_LABEL_ID: 'db-url-copy-label',
  ENGINE_LIST_ID: 'db-engine-list',
  ENGINE_OPTION_ID_PREFIX: 'db-engine-opt-',
  URL_ID: 'db-url',
  URL_ERROR_ID: 'db-url-error',
  URL_COPY_ID: 'db-url-copy',
  PASSWORD_ID: 'db-password',
  PASSWORD_TOGGLE_ID: 'db-password-toggle',
  ERROR_EXTRA_ID: 'db-error-extra',
  ERROR_DETAILS_TOGGLE_ID: 'db-error-details-toggle',
  ERROR_DETAILS_ID: 'db-error-details',
  USE_TLS_REQUIRE_ID: 'db-use-tls-require',
  ROW_URL: 'url',
  ROW_ENGINE: 'engine',
  ROW_SCHEMAS: 'schemas',
  /** Campo Schemas: chips + input com dropdown inline. */
  SCHEMAS_ID: 'db-schemas',
  SCHEMAS_LABEL_ID: 'db-schemas-label',
  SCHEMAS_BOX_ID: 'db-schemas-box',
  SCHEMAS_CHIPS_ID: 'db-schemas-chips',
  SCHEMAS_LIST_ID: 'db-schemas-list',
  SCHEMAS_OPTION_ID_PREFIX: 'db-schemas-opt-',
  /** Atributos de dados dos chips e botões `×`. */
  SCHEMA_CHIP_ATTR: 'data-schema-chip',
  SCHEMA_REMOVE_ATTR: 'data-schema-remove',
  SCHEMA_OPTION_ATTR: 'data-schema-opt',
  SCHEMA_CHIP_MISSING_CLASS: 'missing',
  /** Ações do rodapé: agrupadas à direita e com quebra de linha quando não cabem. */
  FOOTER_ACTIONS_ID: 'db-footer-actions',
} as const;

/** Separa os nomes de schema digitados/colados (`public, sales`). */
export const SCHEMA_SEPARATOR = ',';

export const TRANSPORT_EVENT = {
  INIT: 'init',
  UPDATE: 'update',
  DELTA: 'delta',
  RESULT: 'result',
  PATCH_REJECTED: 'patch_rejected',
  EXTERNAL_CHANGE: 'external_change',
  WORKSPACE_FILES: 'workspace_files',
  GIT_BASE_RESULT: 'git_base_result',
  ACP_EVENT: 'acp_event',
  /** Só no `postMessage` do VS Code (o CLI usa `external_change`). */
  VSCODE_EXTERNAL_CHANGE: 'externalChange',
  DIAGNOSTICS: 'diagnostics',
  TEST_CONNECTION_RESULT: 'test_connection_result',
  INTROSPECT_RESULT: 'introspect_result',
  CONNECTIONS_CHANGED: 'connections_changed',
} as const;

export const TRANSPORT_COMMAND = {
  AUTH: 'auth',
  APPLY_PATCH: 'apply_patch',
  SAVE_DOCUMENT: 'save_document',
  SAVE_LAYOUT: 'save_layout',
  SAVE_GUIDE_STATE: 'save_guide_state',
  GIT_BASE: 'git_base',
  ACP_COMMAND: 'acp_command',
  CHECK_CLI: 'check_cli',
  TEST_CONNECTION: 'test_connection',
  INTROSPECT: 'introspect',
  EXPORT_FILE: 'export_file',
  OPEN_FILE: 'open_file',
  READY: 'ready',
  DIAGNOSTICS: 'diagnostics',
  NEW_FILE: 'new_file',
  SAVE_SESSION: 'save_session',
} as const;

/** Endpoints HTTP e caminho do WebSocket do servidor local (`dbml run`). */
export const TRANSPORT_HTTP = {
  WS_SCHEME: 'ws://',
  /** Página servida por HTTPS (proxy TLS): o navegador bloqueia `ws://` como conteúdo misto. */
  WS_SCHEME_SECURE: 'wss://',
  PAGE_PROTOCOL_SECURE: 'https:',
  WS_PATH: '/ws',
  /** Falhas seguidas antes da primeira conexão que fazem o cliente desistir do `/ws` (sem erro visível). */
  MAX_INITIAL_CONNECT_FAILURES: 3,
  INTROSPECT_TEST_URL: '/api/introspect/test',
  INTROSPECT_URL: '/api/introspect',
  METHOD_POST: 'POST',
  CONTENT_TYPE_HEADER: 'Content-Type',
  CONTENT_TYPE_JSON: 'application/json',
} as const;

/** Token de sessão do `dbml run`: lido uma vez da URL inicial, salvo em memória/`sessionStorage` e enviado só por cabeçalho (`/api/*`) ou primeira mensagem (`/ws`). */
export const SESSION_TOKEN = {
  QUERY_PARAM: 'token',
  STORAGE_KEY: 'dbml-token',
  HEADER_NAME: 'X-DBML-Token',
  GLOBAL_NAME: '__DBML_TOKEN__',
  WS_CLOSE_UNAUTHORIZED: 4401,
} as const;

/** Tipos MIME e extensões usados ao baixar exportações no navegador. */
export const EXPORT_DOWNLOAD = {
  JPG_EXT: '.jpg',
  JPEG_EXT: '.jpeg',
  SVG_EXT: '.svg',
  MIME_JPEG: 'image/jpeg',
  MIME_PNG: 'image/png',
  MIME_SVG: 'image/svg+xml;charset=utf-8',
  MIME_TEXT: 'text/plain;charset=utf-8',
} as const;

/** Prefixos dos logs de console da camada de transporte. */
export const TRANSPORT_LOG = {
  MOCK_VSCODE_POST: '[Mock VS Code postMessage]',
  WS_MESSAGE_ERROR: 'Erro ao processar mensagem WebSocket:',
  WS_CONNECT_ERROR: 'Falha ao conectar WebSocket:',
} as const;

/** Constantes do painel ACP (Agent Client Protocol) no workbench web. */
export const ACP_PANEL_ID = 'acp-panel';
export const ACP_STORAGE_KEY = 'dbmodeling.acp.profile';
export const ACP_SESSIONS_STORAGE_KEY = 'dbmodeling.acp.sessions';
export const ACP_MAX_SAVED_SESSIONS = 50;
export const ACP_MAX_MESSAGES = 200;
export const ACP_PANEL_WIDTH_PX = 340;
/** Folga (px) para o transcript ainda contar como "no fim" e seguir a resposta. */
export const ACP_SCROLL_BOTTOM_THRESHOLD_PX = 24;
export const ACP_QUICK_PROMPTS = [
  'Review this schema for missing indexes and foreign keys',
  'Add created_at and updated_at timestamps to all tables',
  'Suggest normalization improvements for this schema',
] as const;
/** Atributos `data-*` do painel ACP (delegação de eventos) e chaves equivalentes em `dataset`. */
export const ACP_ATTR = {
  RESUME: 'data-acp-resume',
  DEL_SESSION: 'data-acp-del-session',
  AGENT: 'data-acp-agent',
  ACT: 'data-acp-act',
  CMD: 'data-acp-cmd',
  ARGS: 'data-acp-args',
  QUICK: 'data-acp-quick',
  TRANSCRIPT: 'data-acp-transcript',
  PERM: 'data-acp-perm',
  OPT: 'data-acp-opt',
  DENY: 'data-acp-deny',
  OPEN_PICKER: 'data-acp-open-picker',
  CLOSE_PICKER: 'data-acp-close-picker',
  PICKER_SEARCH: 'data-acp-picker-search',
  AGENT_SEARCH: 'data-acp-agent-search',
  COPY: 'data-acp-copy',
  PICK_VAL: 'data-acp-pick-val',
  PROMPT: 'data-acp-prompt',
  AUTH: 'data-acp-auth',
  DIFF: 'data-acp-diff',
  PLAN: 'data-acp-plan',
  PLAN_ENTRY: 'data-acp-plan-entry',
  NOTICE: 'data-acp-notice',
} as const;
export const ACP_DATASET = {
  RESUME: 'acpResume',
  DEL_SESSION: 'acpDelSession',
  AGENT: 'acpAgent',
  ACT: 'acpAct',
  QUICK: 'acpQuick',
  PERM: 'acpPerm',
  OPT: 'acpOpt',
  OPEN_PICKER: 'acpOpenPicker',
  PICK_VAL: 'acpPickVal',
  COPY: 'acpCopy',
  AUTH: 'acpAuth',
} as const;
/** Valores de `data-acp-act`. */
export const ACP_ACT = {
  TOGGLE_SESSIONS: 'toggle-sessions',
  TOGGLE_MENU: 'toggle-menu',
  TOGGLE_CONFIG: 'toggle-config',
  SAVE_CONNECT: 'save-connect',
  DISCONNECT: 'disconnect',
  CLOSE: 'close',
  SEND: 'send',
  CANCEL: 'cancel',
  REFRESH_AGENTS: 'refresh-agents',
  TOGGLE_ALL_AGENTS: 'toggle-all-agents',
  RETRY: 'retry',
} as const;
/** Chave do seletor de modo (as demais chaves são ids de `configOptions`). */
export const ACP_MODE_PICKER_KEY = '__mode__';
export const ACP_THREAD_ID_PREFIX = 'thread-';
/** Categoria de config option que duplica o seletor de modo nativo. */
export const ACP_MODE_CATEGORY = 'mode';
/** Comandos que sabem baixar o agente sozinhos (`npx`/`uvx`). */
export const ACP_SELF_INSTALLING_COMMANDS: readonly string[] = ['npx', 'uvx'];
/** Limites de texto (caracteres) para títulos de sessão salva e do cabeçalho. */
export const ACP_SESSION_TITLE_MAX = 48;
export const ACP_HEADER_TITLE_MAX = 34;
export const ACP_ELLIPSIS = '…';
/** Barra de progresso de instalação: % sem total conhecido e conversão para MB. */
export const ACP_PROGRESS = {
  MAX_PCT: 100,
  PARTIAL_PCT: 55,
  IDLE_PCT: 35,
  BYTES_PER_MB: 1048576,
  MB_DECIMALS: 1,
} as const;
/** Tamanhos (px) dos ícones do painel. */
export const ACP_ICON_PX = { SM: 12, MD: 13, LG: 14 } as const;
/** Prefixos de erro do adaptador removidos antes de exibir o cartão de falha. */
export const ACP_ERROR_CLEANUP: readonly RegExp[] = [/^ACP protocol error:\s*/i, /^Internal error:\s*/i, /:\s*\{[\s\S]*\}\s*$/];
/** Comando de instalação citado entre crases na mensagem de erro do agente. */
export const ACP_INSTALL_COMMAND = /`((?:npm|brew|cargo|pip|uv tool) install[^`]*)`/;
/** Altura máxima (px) da lista de agentes. */
export const ACP_AGENT_LIST_MAX_H_PX = 260;
/** Textos do painel ACP (ainda não traduzidos). */
export const ACP_TEXT = {
  DEFAULT_TITLE: 'ACP Agent',
  NEW_THREAD: (name: string) => `New ${name} Thread`,
  SAVED_SESSIONS: 'Saved Sessions',
  NO_SESSIONS: 'No saved sessions yet. Start a thread with + to save it automatically.',
  DELETE_SESSION: 'Delete session',
  MSGS: 'msgs',
  AGENT: 'Agent',
  SEARCH_AGENTS: 'Search agents…',
  REFRESH: 'Refresh',
  REFRESHING: 'Refreshing…',
  NO_AGENTS: 'No matching agents',
  EXPLORE: (count: number) => `Explore More Agents (${count})`,
  CLOSE_AGENTS: 'Close agent list',
  SHOW_INSTALLED: 'Show Installed Only',
  SET_UP: 'Set up',
  DOWNLOAD: 'Download',
  NOT_FOUND: 'Not found',
  ADD_AGENTS: 'Add Custom Agent',
  CUSTOM_AGENT: 'Custom ACP Agent',
  CMD_PLACEHOLDER: 'e.g. agy, claude-code-acp, gemini',
  ARGS_PLACEHOLDER: 'Arguments (optional)',
  CONNECT: 'Connect',
  SETTING_UP: 'Setting up',
  MB: 'MB',
  AGENT_READY: 'Agent ready',
  EDITS_HINT: 'Edits apply directly to your DBML buffer with full undo support.',
  TOOL_RUNNING: 'running',
  PLAN: 'Plano',
  CONTEXT_NOT_RESTORED:
    'Este agente não retomou o contexto: a conversa acima é só o histórico salvo e ele não se lembra dela.',
  START_FAILED: 'Could not start agent',
  INSTALL_REQUIRED: 'Installation required',
  COPY_INSTALL: 'Copy install command',
  RETRY: 'Try again',
  CHOOSE_ANOTHER: 'Choose another agent',
  PERMISSION_REQUIRED: 'Permission required:',
  DENY: 'Deny',
  SELECT_MODE: 'Select Mode',
  NO_MATCHES: 'No matching options',
  SEARCH: 'Search…',
  NEW_AGENT_THREAD: 'New External Agent Thread',
  STOP: 'Stop',
  CLOSE_PANEL: 'Close Agent Panel',
  PROMPT_PLACEHOLDER: 'Ask about this schema… (Enter to send)',
  CANCEL: 'Cancel',
  SEND: 'Send',
  PREPARING_DOWNLOAD: 'Preparing download…',
} as const;

/** Códigos de erro de `git_base_result` (CLI `dbml run` e extensão VS Code usam os mesmos). */
export const GIT_BASE_ERROR = {
  GIT_UNAVAILABLE: 'git_unavailable',
  NOT_A_REPO: 'not_a_repo',
  NO_COMMITS: 'no_commits',
  UNTRACKED: 'untracked',
  NOT_UTF8: 'not_utf8',
  OTHER: 'other',
} as const;

/** Erros do modo Comparar além dos de `git_base_result`. */
export const DIFF_ERROR = {
  BASE_INVALID: 'base_invalid',
  HEAD_INVALID: 'head_invalid',
  UNSUPPORTED: 'unsupported',
  DATABASE_INVALID: 'database_invalid',
  DATABASE_FAILED: 'database_failed',
} as const;

/** Modo Comparar: textos que não são traduzidos (símbolos, ids de DOM e atributos). */
export const DIFF_PANE_ID = 'diff';
export const DIFF_ACT = {
  FOCUS: 'diff-focus',
  RETRY: 'diff-retry',
  EXIT: 'ToggleDiff',
  /** Traz um item do banco para o modelo. */
  BRING: 'diff-bring',
  BRING_ALL: 'diff-bring-all',
  MIGRATE: 'GenerateMigration',
  MIGRATION_CLOSE: 'diff-migration-close',
  DIALECT: 'diff-migration-dialect',
  DIRECTION: 'diff-migration-direction',
  RENAME: 'diff-migration-rename',
  COPY_SQL: 'diff-migration-copy',
  SAVE_SQL: 'diff-migration-save',
} as const;
/** Dialetos da migração, com os ids de `SqlDialect` (crates/core/dbml-analysis). */
export const MIGRATION_DIALECTS = [
  { id: 'postgres', label: 'PostgreSQL' },
  { id: 'mysql', label: 'MySQL' },
  { id: 'sqlite', label: 'SQLite' },
  { id: 'sqlserver', label: 'SQL Server' },
  { id: 'oracle', label: 'Oracle' },
] as const;
export const MIGRATION_DIRECTION = { UP: 'up', DOWN: 'down' } as const;
/** Códigos de aviso, iguais a `WarningCode` (crates/core/dbml-analysis). */
export const MIGRATION_WARNING = {
  TABLE_DROPPED: 'table_dropped',
  COLUMN_DROPPED: 'column_dropped',
  TYPE_NARROWED: 'type_narrowed',
  NOT_NULL_WITHOUT_DEFAULT: 'not_null_without_default',
  ENUM_VALUE_REMOVED: 'enum_value_removed',
  POSSIBLE_RENAME: 'possible_rename',
  UNSUPPORTED: 'unsupported',
  TABLE_REBUILT: 'table_rebuilt',
  NEEDS_EMPTY_COLUMN: 'needs_empty_column',
  CHECK_BLOCKS_RENAME: 'check_blocks_rename',
} as const;
export const MIGRATION_FILE = { PREFIX: 'migration', EXTENSION: 'sql' } as const;
/** Cor (variável CSS do tema) por status: verde = adicionado, âmbar = modificado, vermelho = removido. */
export const DIFF_STATUS_COLOR_VAR = {
  added: 'var(--ok)',
  modified: 'var(--warning)',
  removed: 'var(--danger)',
} as const;
/** Opacidade (0-1) dos cartões fantasma de itens removidos. */
export const DIFF_GHOST_OPACITY = 0.55;
/** Espessura (px de mundo) das arestas adicionadas/modificadas. */
export const DIFF_EDGE_WIDTH = 2.2;
/** Traço tracejado das arestas removidas (`stroke-dasharray`). */
export const DIFF_GHOST_DASH = '6 4';
/** Traço tracejado (`stroke-dasharray`, px do minimapa) do contorno dos cartões fantasma no minimapa. */
export const MINIMAP_GHOST_DASH = '3 2';
/** Espessura (px de mundo) da aresta removida. */
export const DIFF_GHOST_EDGE_WIDTH = 1.6;
/** Largura (px) e altura estimada de um cartão de enum (espelha `.card.enum-card` no CSS). */
export const ENUM_CARD_W = 220;
export const ENUM_CARD_HEAD_H = 40;
export const ENUM_CARD_ROW_H = 26;
export const ENUM_CARD_PAD_H = 12;
/** Zoom mínimo ao focar um item do resumo (não afasta a vista se já estiver perto). */
export const DIFF_FOCUS_MIN_ZOOM = 0.85;
/** Folga (px de mundo) ao enquadrar o item focado. */
export const DIFF_FOCUS_PAD = 40;

export const GUIDE_STORAGE_KEY = {
  ONBOARDING_DONE: 'dbmodeling.onboardingDone',
  SAMPLE_SHOWN: 'dbmodeling.sampleShown',
  LAST_SEEN_VERSION: 'dbmodeling.lastSeenVersion',
} as const;

export const SAMPLE_DOC_NAME = 'example.dbml';
/** ID virtual do documento de exemplo em memória: nunca é gravado em disco nem enviado ao host. */
export const VIRTUAL_SAMPLE_DOC_ID = '__virtual__:example.dbml';
export const UNTITLED_DOC_NAME = 'untitled.dbml';

export const TOUR_GEOM = {
  HOLE_PAD_PX: 6,
  HOLE_MIN_POS_PX: 2,
  CARD_GAP_PX: 14,
  CARD_WIDTH_PX: 320,
  CARD_HEIGHT_EST_PX: 180,
  VIEWPORT_MARGIN_PX: 12,
  ARROW_MIN_OFFSET_PX: 20,
  FALLBACK_VIEWPORT_W_PX: 1024,
  FALLBACK_VIEWPORT_H_PX: 720,
} as const;

export const TOUR_ACTION = {
  SKIP: 'skip',
  PREV: 'prev',
  NEXT: 'next',
} as const;

export const TRANSPORT_ERROR = {
  CONNECTION_CLOSED: 'Connection closed',
  OFFLINE_CONFLICT: 'Document changed while offline; reconcile or export your changes',
  NOT_SYNCED: 'Not synced with the host yet; wait for the document to load',
  INTROSPECT_CANCELLED: 'Introspection cancelled',
  DISCONNECTED_SAVE: 'Disconnected; reconnect and save again',
  DISCONNECTED_COMPARE: 'Disconnected; reconnect and compare again',
  CONNECTION_LOST_SAVE: 'Connection lost; reconnect and save again',
  CONNECTION_LOST_COMPARE: 'Connection lost; reconnect and compare again',
  /** Comando do painel de agente com o socket fechado (o painel é em inglês, como o resto dele). */
  ACP_OFFLINE: 'Not connected to the server; wait for it to reconnect and try again',
} as const;

/** Mensagem de erro de uma chamada HTTP ao servidor local sem corpo `error`. */
export const transportRequestFailed = (status: number): string => `Request failed (${status})`;

export const JUNCTION_INPUT_ID = 'insp-junction-name';

/** Seletor de destino da FK no inspetor (#239): filtro, escolher uma tabela e cancelar. */
export const FK_PICK = {
  INPUT_ID: 'insp-fk-pick-filter',
  ACT_CHOOSE: 'fk-pick-choose',
  ACT_CANCEL: 'fk-pick-cancel',
} as const;

/** `kind` devolvido por `fk_target` no Wasm. */
export const FK_TARGET_KIND = {
  INFERRED: 'inferred',
  AMBIGUOUS: 'ambiguous',
  UNAVAILABLE: 'unavailable',
} as const;

export const JUNCTION_ACTION = {
  START: 'start-junction',
  CONFIRM: 'confirm-junction',
  CANCEL: 'cancel-junction',
} as const;

// ---- Live Collaborative Room (`live-collab-room`) ----
// O protocolo (tags, limites, chaves do Y.Doc, paleta) mora no pacote neutro `packages/collab-protocol`.

export {
  COLLAB_CRYPTO,
  COLLAB_DOC_KEYS,
  COLLAB_FRAME,
  COLLAB_HASH_PARAM,
  COLLAB_ORIGIN,
  COLLAB_PEER_COLORS,
  COLLAB_PROTOCOL_VERSION,
  COLLAB_ROUTES,
} from '../../collab-protocol/src/index';

/** Limites do protocolo + os da UI do workbench web. */
export const COLLAB_LIMITS = {
  ...COLLAB_PROTOCOL_LIMITS,
  MAX_VISIBLE_AVATARS: 4,
  CURSOR_LERP_FACTOR: 0.3,
} as const;

/** Origem da sala em `GET /api/room/status`: só `share` (terminal) é adotada por uma aba nova. */
export const COLLAB_ROOM_ORIGIN = { SHARE: 'share', UI: 'ui' } as const;

export const COLLAB_STORAGE_KEY = {
  DISPLAY_NAME: 'dbmodeling.collab.displayName',
  RELAY_URL: 'dbmodeling.collab.relayUrl',
  /** Modo de hospedagem escolhido no popover (só os valores de `COLLAB_HOST_MODE`). */
  HOST_MODE: 'dbmodeling.collab.hostMode',
} as const;

export const ID_TOOL_COLLAB = 'tool-collab';
export const ID_COLLAB_POPOVER = 'collab-popover';
export const ID_COLLAB_BAR = 'collab-live-bar';
export const ID_COLLAB_OVERLAY = 'collab-presence-overlay';
export const ID_COLLAB_NAME_INPUT = 'collab-name-input';
export const ID_COLLAB_RELAY_INPUT = 'collab-relay-input';
export const ID_COLLAB_RELAY_SECRET_INPUT = 'collab-relay-secret-input';
export const ID_COLLAB_JOIN_INPUT = 'collab-join-input';
export const ID_COLLAB_ANSWER_INPUT = 'collab-answer-input';
export const ID_COLLAB_STUN_INPUT = 'collab-stun-input';
export const ID_COLLAB_P2P_NOTICE = 'collab-p2p-notice';
export const ID_COLLAB_TRANSPORT_STATUS = 'collab-transport-status';

/** Papéis na sala (valores do protocolo). */
export const COLLAB_ROLE = {
  HOST: 'host',
  EDITOR: 'editor',
  VIEWER: 'viewer',
} as const;

/** Modos de hospedagem do popover. Só os `P2P_*` anunciam `p2p-v1` (D15: os demais seguem como na v0.6). */
export const COLLAB_HOST_MODE = {
  LOCAL: 'local',
  RELAY: 'relay',
  P2P_RELAY: 'p2p-relay',
  P2P_DIRECT: 'p2p-direct',
} as const;

export type CollabHostMode = (typeof COLLAB_HOST_MODE)[keyof typeof COLLAB_HOST_MODE];

/** Valores de `data-collab-act` do popover da sala (template e despachante usam os mesmos). */
export const COLLAB_ACT = {
  TOGGLE_POPOVER: 'toggle-popover',
  START: 'start',
  STOP: 'stop',
  LEAVE: 'leave',
  FORCE_RELAY: 'force-relay',
  NEW_DIRECT_INVITE: 'new-direct-invite',
  ACCEPT_ANSWER: 'accept-answer',
  COPY_DIRECT_INVITE: 'copy-direct-invite',
  COPY_DIRECT_ANSWER: 'copy-direct-answer',
  COPY_EDITOR: 'copy-editor',
  COPY_VIEWER: 'copy-viewer',
  JOIN: 'join',
  CLOSE: 'close',
  TOGGLE_ALLOW_P2P: 'toggle-allow-p2p',
} as const;

/** Rótulos da UI da sala (chaves do catálogo i18n, em pt-BR). */
export const COLLAB_LABEL = {
  HOST: 'Host',
  LIVE: 'Ao vivo',
  VIEW_ONLY: 'Somente leitura',
  /** Estado entre abrir a sala e chegar o `welcome` (não é Viewer nem somente leitura). */
  CONNECTING: 'Conectando à sala…',
  /** Campo opcional do segredo do relay (mesmo rótulo do Desktop; nunca persistido). */
  RELAY_SECRET: 'Segredo do relay (opcional)',
  MODE_LOCAL: 'Rede local',
  MODE_RELAY: 'Relay E2EE',
  MODE_P2P_RELAY: 'Sala P2P (com relay de sinalização)',
  MODE_P2P_DIRECT: 'Sala P2P direta (sem servidor)',
  /** Aviso inline (sem modal) ao escolher ou entrar numa Sala P2P. */
  P2P_IP_NOTICE: 'Conexão direta: os participantes veem seu IP.',
  /** Estado do transporte (mesmos textos no Desktop e no VS Code). */
  STATUS_DIRECT: 'Direto (P2P)',
  STATUS_CONNECTING: 'Conectando direto…',
  STATUS_RELAY: 'Via relay',
  STATUS_TITLE: 'Transporte da sala',
  PEER_DIRECT_ICON_TITLE: 'Conexão direta (P2P)',
  FORCE_RELAY: 'Forçar via relay',
  P2P_SETTINGS: 'Conexão direta (P2P)',
  HOST_MODE_GROUP: 'Hospedar sala',
  ALLOW_P2P: 'Permitir conexão direta (P2P) ao entrar',
  STUN_LABEL: 'Servidores STUN (um por linha; vazio desliga)',
  INVITE_DIRECT: 'Convidar sem servidor',
  INVITE_COPY: 'Copiar convite',
  INVITE_COPIED: 'Convite copiado',
  INVITE_QR_ALT: 'QR do convite',
  INVITE_QR_TOO_LONG: 'Convite grande demais para QR: use o texto.',
  ANSWER_LABEL: 'Colar código de resposta',
  ANSWER_ACCEPT: 'Aceitar resposta',
  ANSWER_ACCEPTED: 'Convidado conectado',
  ANSWER_CODE_LABEL: 'Código de resposta (envie ao Host)',
  ANSWER_COPY: 'Copiar código de resposta',
  ANSWER_COPIED: 'Código de resposta copiado',
  ANSWER_QR_ALT: 'QR do código de resposta',
  JOIN_ROOM: 'Entrar na sala',
  DIRECT_WAITING: 'Aguardando o Host aceitar o código de resposta…',
} as const;

/** Mensagens da sala (chaves do catálogo i18n, em pt-BR). */
export const COLLAB_MSG = {
  VIEWER_READ_ONLY: 'Somente leitura (Viewer)',
  TEXT_UNDO_IN_ROOM: 'Em sala ao vivo, desfazer não reescreve o texto: edite no editor.',
  INVITE_INVALID: 'Link de convite inválido: faltam sala, token ou a chave (k)',
  ROOM_FULL: 'A sala ao vivo está cheia',
  ROOM_CLOSED: 'A sala ao vivo foi encerrada pelo Host',
  ROOM_UNAUTHORIZED: 'Acesso negado à sala ao vivo (link inválido ou expirado)',
  CONNECTION_LOST: 'Conexão com a sala ao vivo perdida',
  CONNECT_TIMEOUT: 'Não foi possível conectar à sala ao vivo. Voltando ao modo local.',
  /** `{}` = relay e motivo devolvidos pelo servidor local (#259). */
  RELAY_REGISTER_FAILED: 'Não foi possível registrar a sala no relay: {}',
  /** Sala direta (spec `collab-p2p`, "Sala direta sem servidor"). */
  DIRECT_INVITE_USED: 'Convite já usado',
  DIRECT_INVITE_EXPIRED: 'Convite expirado — gere um novo',
  DIRECT_INVITE_INVALID: 'Convite inválido ou adulterado',
  DIRECT_CONNECTION_LOST: 'Conexão perdida — peça um novo convite',
  DIRECT_RECONNECT_EXHAUSTED: 'Não foi possível conectar. Gere um convite novo.',
  DIRECT_UNAVAILABLE: 'Sala direta indisponível neste servidor',
  P2P_FORCED_RELAY: 'Conexão direta encerrada: sala via relay',
  P2P_NOT_ACTIVE: 'Não há conexão direta ativa',
  P2P_ENABLED: 'Conexão direta (P2P) habilitada',
  P2P_DISABLED: 'Conexão direta (P2P) desabilitada',
} as const;

/** Palette (`ActionId`): grupo e rótulos "Colaboração: …" (iguais nas 3 modalidades). */
export const COLLAB_PALETTE = {
  GROUP: 'Colaboração',
  HOST_P2P_ROOM: 'Colaboração: hospedar sala P2P',
  TOGGLE_P2P: 'Colaboração: alternar conexão direta (P2P)',
  FORCE_RELAY: 'Colaboração: forçar via relay',
  INVITE_DIRECT: 'Colaboração: convidar sem servidor',
  ACCEPT_ANSWER: 'Colaboração: aceitar resposta de convidado',
  JOIN_ROOM: 'Colaboração: entrar em sala',
} as const;

/** Preferências de P2P (`collab.p2p.*`) e seus padrões. */
export const COLLAB_P2P_SETTINGS = {
  /** Chave `collab.p2p.allowAsGuest`: o convidado pode tentar a conexão direta (padrão `true`). */
  ALLOW_AS_GUEST_KEY: 'collab.p2p.allowAsGuest',
  /** Chave `collab.p2p.stunServers`: lista STUN (`[]` desliga). */
  STUN_SERVERS_KEY: 'collab.p2p.stunServers',
  ALLOW_AS_GUEST_DEFAULT: true,
  /** No máximo 2 STUN públicos por padrão (Cloudflare e Google). */
  STUN_SERVERS_DEFAULT: COLLAB_PROTOCOL_RTC.DEFAULT_STUN_SERVERS,
  /** Teto de servidores STUN aceitos na lista do usuário. */
  STUN_SERVERS_MAX: 4,
  STUN_URI_PREFIXES: ['stun:', 'stuns:'],
  STUN_SEPARATOR_RE: /[\n,;]+/,
} as const;

/** Endpoints da Sala direta no servidor local (`dbml run`). */
export const COLLAB_DIRECT_ROUTES = {
  START: '/api/room/direct/start',
  INVITE: '/api/room/direct/invite',
  ACCEPT: '/api/room/direct/accept',
} as const;

/** Códigos de erro devolvidos por `COLLAB_DIRECT_ROUTES.ACCEPT` / `.INVITE` (campo `code` do JSON). */
export const COLLAB_DIRECT_ERROR = {
  USED: 'invite_used',
  EXPIRED: 'invite_expired',
  INVALID: 'invite_invalid',
  LIMIT: 'invite_limit',
} as const;

/** Limites do guest direto e do QR. */
export const COLLAB_DIRECT_UI = {
  /** Espera máxima pela coleta de candidatos ICE da resposta (ms). */
  GATHER_TIMEOUT_MS: 4000,
  /** QR: lado do módulo em px e margem (módulos). */
  QR_CELL_SIZE: 3,
  QR_MARGIN: 2,
  /** QR: nível de correção de erros (L = máxima capacidade; convite cabe em ~1 KB). */
  QR_ECC: 'L',
  /** QR: versão automática. */
  QR_AUTO_TYPE: 0,
  /** QR: acima disso (caracteres) não se gera QR (capacidade máxima do QR em bytes, ECC L). */
  QR_MAX_CHARS: 2953,
} as const;

/** Dimensões e limites da apresentação da sala no canvas (px de tela, salvo indicação). */
export const COLLAB_UI = {
  /** Altura (unidades do mundo) de uma tabela sem esquema conhecido, para o halo. */
  FALLBACK_CARD_H: 120,
  /** Folga do halo em volta do cartão (cada lado). */
  HALO_PAD: 3,
  /** Máximo de caracteres do nome exibido no halo e no cursor. */
  NAME_MAX_CHARS: 18,
  /** Intervalo mínimo entre avisos de "somente leitura" (ms). */
  READ_ONLY_TOAST_INTERVAL_MS: 3000,
  /** Prazo (ms) para o `welcome` da sala chegar; passado isso o Host volta ao modo local. */
  CONNECT_TIMEOUT_MS: 15000,
  /**
   * Debounce (ms) da gravação do `.dbml` na Sala direta, onde o documento vive no navegador do Host
   * (igual ao `HOST_FLUSH_DEBOUNCE_MS` do ator da sala com servidor).
   */
  DIRECT_SAVE_DEBOUNCE_MS: 400,
} as const;

/** Cabeçalhos/valores HTTP usados pela API de sala do servidor local. */
export const COLLAB_HTTP = {
  AUTHORIZATION: 'Authorization',
  BEARER_PREFIX: 'Bearer ',
  CONTENT_TYPE: 'Content-Type',
  JSON: 'application/json',
  METHOD_POST: 'POST',
  /** O servidor local não conseguiu registrar a sala no relay externo (#259). */
  STATUS_BAD_GATEWAY: 502,
  /** Global injetada pelo servidor com o token de sessão do documento. */
  TOKEN_GLOBAL: SESSION_TOKEN.GLOBAL_NAME,
} as const;

/** Modo "só sala": o shell servido pelo `dbml relay` não tem sessão de documento (`/ws` clássico). */
export const COLLAB_SHELL_MODE = {
  META_NAME: 'dbml-mode',
  META_RELAY: 'relay',
  /** O servidor foi iniciado com `--public-demo`: edições são descartáveis e o rascunho fica no navegador. */
  META_DEMO: 'demo',
  /** Trecho do hash que identifica um link de convite. */
  ROOM_HASH_MARKER: 'room=',
} as const;

/** Constantes de UI para recursos do DBML 2025–2026 (Records, Lineage, Custom Properties). */
export const DBML_2026_UI = {
  RECORDS_PAGE_SIZE: 50,
  LINEAGE_DASH: '6 4',
  LINEAGE_STROKE_WIDTH: 1.6,
  LINEAGE_ARROW_SIZE: 6,
  LINEAGE_DEFAULT_COLOR: '#00b1ba',
  ACT_DEL_INH_COL: 'del-inh-col',
  ACT_ADD_PROP: 'add-prop',
  ACT_DEL_PROP: 'del-prop',
  ACT_ADD_REC: 'add-rec',
  ACT_DEL_REC: 'del-rec',
  ACT_OPEN_EDITOR_RECORDS: 'open-editor-records',
  EDIT_PROP_KEY: 'propkey',
  EDIT_PROP_VALUE: 'propvalue',
  EDIT_RECORD_CELL: 'reccell',
} as const;


/** Edição básica no canvas: mover com setas, alinhar, colar e nível de detalhe do cartão. */
export const CANVAS_EDIT = {
  /** Passo das setas (unidades do mundo) e, com Shift, o passo fino. */
  MOVE_STEP: 8,
  MOVE_STEP_FINE: 1,
  /** Mínimo de tabelas para alinhar e para distribuir (espelha `layout::DISTRIBUTE_MIN`). */
  ARRANGE_MIN: 2,
  DISTRIBUTE_MIN: 3,
  /** Deslocamento entre tabelas coladas sem origem no documento (unidades do mundo). */
  PASTE_CASCADE_STEP: 24,
  /** Distância (unidades do mundo) acima do centro da vista em que a tabela nova sem origem é colocada. */
  PASTE_ANCHOR_Y: 60,
  /** Tipo MIME do texto na área de transferência. */
  CLIPBOARD_TEXT: 'text/plain',
  /** Eventos DOM da área de transferência. */
  EVENT_COPY: 'copy',
  EVENT_CUT: 'cut',
  EVENT_PASTE: 'paste',
  /** Teclas do menu de contexto pelo teclado. */
  KEY_CONTEXT_MENU: 'ContextMenu',
  KEY_F10: 'F10',
  /** "Ver no DBML": linhas de contexto acima da tabela e altura de uma linha do editor (px). */
  REVEAL_CONTEXT_LINES: 3,
  EDITOR_LINE_H: 22,
  /** Atraso (ms) em que o `contextmenu` do navegador, disparado pela mesma tecla, é ignorado. */
  KEY_MENU_DEDUP_MS: 400,
  /** Folga (px) do menu de contexto em relação à borda da janela. */
  MENU_EDGE_GAP: 8,
  /** Deslocamento (px) do menu aberto pelo teclado a partir do canto do cartão. */
  MENU_KEY_OFFSET: 12,
} as const;

/** Padrões de abertura do diagrama (#251/#252). */
export const VIEW_DEFAULTS = {
  /**
   * A partir de quantas tabelas o minimapa abre sozinho, enquanto o usuário não escolheu
   * (espelha `crates/app/src/constants.rs::MINIMAP_AUTO_MIN_TABLES`).
   */
  MINIMAP_AUTO_MIN_TABLES: 12,
  /** Abaixo desta largura (px) o workbench entra no modo estreito (celular, janela estreita). */
  NARROW_MAX_WIDTH_PX: 768,
  /** Classe do `.wb` no modo estreito: painéis por cima do diagrama e rodapé enxuto. */
  NARROW_CLASS: 'narrow',
  /** Largura do rail (px) ao lado do qual o painel por cima do diagrama encosta. */
  NARROW_RAIL_W_PX: 48,
  /** Largura máxima (vw) do painel lateral/inspetor por cima do diagrama. */
  NARROW_PANEL_MAX_VW: 86,
  /** Camada dos painéis por cima do diagrama (acima das ilhas, abaixo de menus e diálogos). */
  NARROW_PANEL_Z: 40,
  /** Camada do banner de rascunho local (acima dos painéis e menus, abaixo do toast). */
  DRAFT_BANNER_Z: 70,
} as const;

/**
 * Busca de área livre para a tabela nova (#230/#251); espelha `layout::FREE_SPOT_GAP` e
 * `layout::FREE_SPOT_MAX_RING`.
 */
export const FREE_SPOT = {
  /** Folga (unidades do mundo) entre a tabela nova e os obstáculos. */
  GAP: 32,
  /** Anéis de candidatos testados em volta do ponto desejado. */
  MAX_RING: 12,
  /** Painéis flutuantes sobre o canvas que a tabela nova não pode ficar embaixo. */
  OVERLAY_IDS: ['legend', 'minimap'] as const,
} as const;

/** Gestos de toque no canvas (#252): um dedo move, pinça dá zoom. */
export const TOUCH_GESTURE = {
  /** `PointerEvent.pointerType` dos dedos. */
  POINTER_TYPE: 'touch',
  /** Partes do canvas que tratam o toque sozinhas (botões, painéis flutuantes). */
  IGNORE_SELECTOR: '.island, .legend, .minimap, .empty, button, input, textarea, select',
  /** Deslocamento mínimo (px) antes de capturar o ponteiro e iniciar o pan (toque rápido continua clicando). */
  DRAG_THRESHOLD_PX: 6,
} as const;

/** `data-act` do inspector para mover coluna. */
export const COLUMN_MOVE_ACT = 'col-move';

/** Classe no contêiner quando o rail fica à direita (CSS espelha o layout a partir dela). */
export const RAIL_RIGHT_CLASS = 'rail-right';

/** Lado do rail (e do painel lateral que anda junto). */
export const RAIL_SIDE = { LEFT: 'left', RIGHT: 'right' } as const;
export type RailSide = (typeof RAIL_SIDE)[keyof typeof RAIL_SIDE];

/** Borda do canvas onde a ilha de ferramentas fica encaixada. */
export const TOOLS_DOCK = { LEFT: 'left', RIGHT: 'right', TOP: 'top', BOTTOM: 'bottom' } as const;
export type ToolsDock = (typeof TOOLS_DOCK)[keyof typeof TOOLS_DOCK];

/** IDs estáveis dos botões do rail (iguais ao Desktop). `palette` e `appearance` nunca se ocultam. */
export const RAIL_BUTTON = {
  FILES: 'files',
  SCHEMA: 'schema',
  PROBLEMS: 'problems',
  EDITOR: 'editor',
  DIFF: 'diff',
  CONNECT: 'connect',
  IMPORT: 'import',
  EXPORT_DBML: 'export-dbml',
  EXPORT_CODE: 'export-code',
  EXPORT_IMAGE: 'export-image',
  AGENT: 'agent',
  THEME: 'theme',
  SHORTCUTS: 'shortcuts',
  PALETTE: 'palette',
  APPEARANCE: 'appearance',
} as const;
export type RailButtonId = (typeof RAIL_BUTTON)[keyof typeof RAIL_BUTTON];

/** Botões ocultáveis, na ordem em que aparecem no rail (e no menu Exibir → Aparência). */
export const RAIL_HIDEABLE = [
  RAIL_BUTTON.FILES,
  RAIL_BUTTON.SCHEMA,
  RAIL_BUTTON.PROBLEMS,
  RAIL_BUTTON.EDITOR,
  RAIL_BUTTON.DIFF,
  RAIL_BUTTON.CONNECT,
  RAIL_BUTTON.IMPORT,
  RAIL_BUTTON.EXPORT_DBML,
  RAIL_BUTTON.EXPORT_CODE,
  RAIL_BUTTON.EXPORT_IMAGE,
  RAIL_BUTTON.AGENT,
  RAIL_BUTTON.THEME,
  RAIL_BUTTON.SHORTCUTS,
] as const satisfies readonly RailButtonId[];
export type RailHideableId = (typeof RAIL_HIDEABLE)[number];

/** Botões que ficam sempre visíveis no rail. */
export const RAIL_ALWAYS_VISIBLE = [RAIL_BUTTON.PALETTE, RAIL_BUTTON.APPEARANCE] as const satisfies readonly RailButtonId[];

/** Os três botões de exportação do rail (o divisor some quando todos estão ocultos). */
export const RAIL_EXPORT_BUTTONS = [
  RAIL_BUTTON.EXPORT_DBML,
  RAIL_BUTTON.EXPORT_CODE,
  RAIL_BUTTON.EXPORT_IMAGE,
] as const satisfies readonly RailButtonId[];

/** Rótulos (chaves de i18n) de cada botão ocultável; os mesmos do `title` do rail. */
export const RAIL_BUTTON_LABEL: Record<RailButtonId, string> = {
  [RAIL_BUTTON.FILES]: 'Arquivos',
  [RAIL_BUTTON.SCHEMA]: 'Tabelas',
  [RAIL_BUTTON.PROBLEMS]: 'Problemas',
  [RAIL_BUTTON.EDITOR]: 'Editor DBML',
  [RAIL_BUTTON.DIFF]: 'Comparar com o git HEAD',
  [RAIL_BUTTON.CONNECT]: 'Conectar ao banco',
  [RAIL_BUTTON.IMPORT]: 'Importar SQL DDL',
  [RAIL_BUTTON.EXPORT_DBML]: 'Exportar DBML',
  [RAIL_BUTTON.EXPORT_CODE]: 'Exportar código',
  [RAIL_BUTTON.EXPORT_IMAGE]: 'Exportar imagem',
  [RAIL_BUTTON.AGENT]: 'Agente ACP',
  [RAIL_BUTTON.THEME]: 'Alternar tema',
  [RAIL_BUTTON.SHORTCUTS]: 'Atalhos de teclado',
  [RAIL_BUTTON.PALETTE]: 'Paleta de comandos',
  [RAIL_BUTTON.APPEARANCE]: 'Aparência',
};

/** Padrões das preferências de layout das barras. */
export const BARS_DEFAULT = {
  RAIL_SIDE: RAIL_SIDE.LEFT,
  TOOLS_DOCK: TOOLS_DOCK.LEFT,
  TOOLS_COLLAPSED: false,
} as const;

/** Geometria e comportamento da ilha de ferramentas. */
export const TOOLS_ISLAND = {
  /** Ilha horizontal (topo/base): largura útil (px, descontadas folgas e reservas) abaixo da qual ela recolhe sozinha. */
  AUTO_COLLAPSE_BELOW_PX: 480,
  /** Ilha vertical (esquerda/direita): altura útil (px) abaixo da qual ela recolhe sozinha. */
  AUTO_COLLAPSE_BELOW_HEIGHT_PX: 460,
  /** Deslocamento (px) do ponteiro antes de o gesto virar arrasto (abaixo disso é clique). */
  DRAG_THRESHOLD_PX: 4,
  /** `data-act` da alça de arrasto (o clique simples nela não faz nada). */
  GRIP_ACT: 'tools-grip',
  /** Prévia do arrasto e zonas de encaixe. */
  PREVIEW_ID: 'tools-drag-preview',
  ZONE_CLASS: 'dock-zone',
  /** Folga (px) entre a ilha e a borda do canvas, e espaço reservado à direita da ilha da base (zoom/minimapa). */
  EDGE_GAP_PX: 12,
  BOTTOM_RESERVE_PX: 244,
  /** Ilha à direita: reserva embaixo (minimapa 136 + 56 de base + folga) para não cobri-lo. */
  RIGHT_RESERVE_BOTTOM_PX: 204,
  /** Ilha no topo: desce esta folga (px) abaixo da barra da sala ao vivo ou do Modo Foco. */
  TOP_BAR_CLEARANCE_PX: 48,
  /** Topo da barra do Modo Foco quando a ilha está encaixada no topo. */
  FOCUS_BAR_BELOW_TOP_DOCK_PX: 64,
  /** Distância (px) do popover Aparência ao rail (largura do rail + folga). */
  RAIL_POPOVER_OFFSET_PX: 54,
  /** Espessura (px) das zonas de encaixe destacadas durante o arrasto. */
  ZONE_SIZE_PX: 56,
  /** Folga (px) entre a ilha e o diagrama ao ajustar à tela. */
  FIT_GAP_PX: 16,
} as const;

/** `data-act` e valores do submenu Exibir → Aparência (layout das barras). */
export const BARS_ACT = {
  /** Abre/fecha o submenu Aparência dentro de Exibir. */
  OPEN_MENU: 'menu:bars',
  /** Abre um submenu de terceiro nível (`data-sub3`). */
  OPEN_SUB: 'menu:bars-sub',
} as const;
export const BARS_SUB = { RAIL_SIDE: 'rail-side', TOOLS_DOCK: 'tools-dock', RAIL_BUTTONS: 'rail-buttons' } as const;
export type BarsSub = (typeof BARS_SUB)[keyof typeof BARS_SUB];

/** Resumo exibido ao lado dos itens fixos da lista de botões. */
export const RAIL_ALWAYS_VISIBLE_HINT = 'sempre visível';

/** Atributo que marca as áreas ancoráveis do tour guiado. O valor é uma lista de alvos separados por espaço. */
export const TOUR_ATTR = 'data-tour';

/** Alvos do tour guiado (`target` em `assets/product-guide.json`, espelho de `TourTarget` em `crates/app/src/guide.rs`). */
export const TOUR_TARGET = {
  CANVAS: 'canvas',
  VIEW_SWITCHER: 'view-switcher',
  TOOLS_ISLAND: 'tools-island',
  RAIL: 'rail',
  INSPECTOR: 'inspector',
  SEARCH: 'search',
  EXPORT_BTN: 'export-btn',
  ZOOM: 'zoom',
  SIDEBAR: 'sidebar',
  MINIMAP: 'minimap',
} as const;
export type TourTargetId = (typeof TOUR_TARGET)[keyof typeof TOUR_TARGET];

/** Nomes antigos de alvo ainda aceitos no JSON (espelha o `#[serde(alias)]` do Desktop). */
export const TOUR_TARGET_ALIASES: Readonly<Record<string, TourTargetId>> = {
  'topbar-add': TOUR_TARGET.TOOLS_ISLAND,
};

/** Alvo do tour guiado do passo de exportação (`data-tour`); no Web mora no rail. */
export const TOUR_EXPORT_TARGET = TOUR_TARGET.EXPORT_BTN;

// ---- Conexões salvas, TLS fraco, fila serial e atalhos por plataforma ----

/** Detecção de plataforma e rótulo do modificador primário (`Cmd` no macOS, `Ctrl` nos demais). */
export const PLATFORM = {
  MAC_RE: /mac|darwin/i,
  MOD_TOKEN: 'Mod',
  MOD_MAC: 'Cmd',
  MOD_OTHER: 'Ctrl',
} as const;

/** Identificador do painel Conexões na barra lateral e no trilho. */
export const CONNECTIONS_PANE_ID = 'connections';

/** Tamanhos, prazos e limites do painel Conexões (D6, D9, ticket 20). */
export const CONNECTIONS_LIMITS = {
  /** Capacidade da pilha de undo do painel (sessão). */
  UNDO_STACK_MAX: 50,
  /** Duração (ms) do toast de Desfazer após apagar conexão/grupo (alinhado a `UNDO_TOAST_TTL_SECS`). */
  UNDO_TOAST_MS: 8_000,
  /** Duração (ms) do toast pós-conexão "Conectado a {nome}. Salvar conexão?". */
  POST_CONNECT_TOAST_MS: 10_000,
  /** Duração padrão (ms) de toasts informativos do workbench. */
  DEFAULT_TOAST_MS: 3_200,
  /** Altura de cada linha da árvore de conexões (px). */
  ROW_HEIGHT_PX: 24,
  /** Janela (ms) para agrupar teclas consecutivas na busca por digitação (type-ahead). */
  TYPE_AHEAD_RESET_MS: 700,
  /** Versão conhecida do esquema `connections.json`. */
  SCHEMA_VERSION: 1,
  /** Revisão inicial de cada entrada gravada. */
  INITIAL_REV: 1,
  /** Primeiro índice numérico ao duplicar conexão (`Nome (2)`). */
  DUPLICATE_FIRST_INDEX: 2,
  /** Máximo de hashes próprios recentes lembrados para supressão de eco. */
  RECENT_HASHES_MAX: 16,
} as const;

/** Endpoints, métodos e códigos de erro da API `/api/connections*` e `/api/introspect`. */
export const CONNECTIONS_HTTP = {
  BASE: '/api/connections',
  GROUPS: '/api/connections/groups',
  connectionUrl: (id: string): string => `/api/connections/${encodeURIComponent(id)}`,
  restoreUrl: (id: string): string => `/api/connections/${encodeURIComponent(id)}/restore`,
  groupUrl: (id: string): string => `/api/connections/groups/${encodeURIComponent(id)}`,
  METHOD_GET: 'GET',
  METHOD_POST: 'POST',
  METHOD_PATCH: 'PATCH',
  METHOD_DELETE: 'DELETE',
  HEADER_IF_MATCH: 'If-Match',
  ERR_NOT_FOUND: 'not_found',
  ERR_CONFLICT: 'conflict',
  ERR_PASSWORD_MISSING: 'password_missing',
  ERR_KEYCHAIN_UNAVAILABLE: 'keychain_unavailable',
  ERR_STORE_CORRUPT: 'store_corrupt',
  ERR_UNSUPPORTED_DIALECT: 'unsupported_dialect',
  ERR_TARGET_CHANGED: 'target_changed',
  ERR_TOCTOU_CHANGED: 'connection_changed',
  ERR_RATE_LIMITED: 'rate_limited',
  ERR_INVALID_INPUT: 'invalid_input',
  HTTP_CONFLICT: 409,
  HTTP_UNPROCESSABLE: 422,
  HTTP_NOT_FOUND: 404,
  HTTP_UNAUTHORIZED_DB_RE: /authenticat|login failed|access denied for user|password|28p01|18456/i,
} as const;

/** Padrões de detecção de host local e criação de nomes/duplicatas (espelham `db-introspect::saved`). */
export const SAVED_MODEL = {
  DEFAULT_HOST: 'localhost',
  SUGGEST_SQLITE_FALLBACK: 'sqlite',
  UNIX_SOCKET_PREFIX: '/',
  LOOPBACK_HOST_LOCAL: 'localhost',
  LOOPBACK_V4_PREFIX: '127.',
  LOOPBACK_V6_SHORT: '::1',
  LOOPBACK_V6_FULL: '0:0:0:0:0:0:0:1',
  DEFAULT_PORT_POSTGRES: 5432,
  DEFAULT_PORT_MYSQL: 3306,
  DEFAULT_PORT_SQLSERVER: 1433,
  OCTET_COUNT_V4: 4,
  OCTET_MAX: 255,
  FNV_OFFSET_BASIS: 0xcbf29ce484222325n,
  FNV_PRIME: 0x100000001b3n,
  FNV_MASK_64: 0xffffffffffffffffn,
} as const;

/** Badges curtos de dialeto exibidos na linha de 24 px do painel Conexões. */
export const DIALECT_SHORT_BADGE = {
  postgres: 'PG',
  mysql: 'MY',
  sqlserver: 'MS',
  sqlite: 'SL',
} as const;

/** IDs e atributos `data-*` do painel Conexões e do diálogo ampliado. */
export const CONNECTIONS_UI = {
  TREE_ID: 'conn-tree',
  SEARCH_INPUT_ID: 'conn-search',
  INLINE_INPUT_ID: 'conn-inline-rename',
  NEW_GROUP_INPUT_ID: 'conn-new-group-input',
  MOVE_SEARCH_ID: 'conn-move-search',
  TOAST_ACTION_ATTR: 'data-toast-act',
  TOAST_ACTION_BTN_ID: 'toast-action-btn',
  ROW_TARGET_ID_PREFIX: 'conn-target-',
  DATA_CONN_ID: 'data-conn-id',
  DATA_GROUP_ID: 'data-group-id',
  DATA_ITEM_KEY: 'data-conn-item',
  UNGROUPED_KEY: '__ungrouped__',
  ACT_SEARCH_TOGGLE: 'conn-search-toggle',
  ACT_SEARCH_CLEAR: 'conn-search-clear',
  ACT_NEW_CONN: 'conn-new',
  ACT_NEW_GROUP: 'conn-new-group',
  ACT_RETRY_LOAD: 'conn-retry-load',
  ACT_TOGGLE_GROUP: 'conn-toggle-group',
  ACT_SELECT_ITEM: 'conn-select',
  ACT_CONNECT: 'conn-connect',
  ACT_MENU: 'conn-menu',
  ACT_WEAK_TLS_CONFIRM: 'conn-weak-tls-confirm',
  ACT_WEAK_TLS_CANCEL: 'conn-weak-tls-cancel',
  ACT_EDIT: 'conn-edit',
  ACT_RENAME: 'conn-rename',
  ACT_MOVE_TO_GROUP: 'conn-move-to-group',
  ACT_ASSIGN_GROUP: 'conn-assign-group',
  ACT_CREATE_AND_MOVE_GROUP: 'conn-create-move-group',
  ACT_DUPLICATE: 'conn-duplicate',
  ACT_COPY_MASKED: 'conn-copy-masked',
  ACT_DELETE: 'conn-delete',
  ACT_GROUP_RENAME: 'conn-group-rename',
  ACT_GROUP_DELETE: 'conn-group-delete',
  TOAST_UNDO: 'conn-toast-undo',
  TOAST_SAVE_AFTER: 'conn-toast-save-after',
} as const;

/** IDs dos novos controles do diálogo "Conectar ao banco" (ticket 07/08). */
export const CONNECT_DIALOG_SAVED = {
  NAME_ID: 'db-name',
  GROUP_TRIGGER_ID: 'db-group-trigger',
  GROUP_VALUE_ID: 'db-group-value',
  GROUP_LIST_ID: 'db-group-list',
  GROUP_NEW_ROW_ID: 'db-group-new-row',
  GROUP_NEW_INPUT_ID: 'db-group-new-input',
  GROUP_NEW_CONFIRM_ID: 'db-group-new-confirm',
  SAVE_PW_ID: 'db-save-password',
  SAVE_PW_LABEL_ID: 'db-save-password-label',
  SAVE_PW_NOTE_ID: 'db-save-password-note',
  SAVE_BTN_ID: 'db-save',
  SAVE_WRAP_ID: 'db-save-wrap',
  SAVE_SPLIT_TRIGGER_ID: 'db-save-split',
  SAVE_SPLIT_MENU_ID: 'db-save-split-menu',
  SAVE_AS_NEW_ID: 'db-save-as-new',
  SAVE_INLINE_MSG_ID: 'db-save-inline-msg',
  WARN_DUP_ID: 'db-warn-dup',
  WARN_DUP_OPEN_ID: 'db-warn-dup-open',
  WARN_NAME_ID: 'db-warn-name',
  WARN_TLS_ID: 'db-warn-tls',
  ROW_NAME_GROUP: 'name-group',
  ROW_SAVE_PW: 'save-pw',
} as const;

/**
 * Desenho dos blocos de grupos recolhidos e das ligações agrupadas (#196). Espelha
 * `crates/diagram-export/src/svg/collapse.rs`, para o SVG sair igual nas três modalidades.
 */
export const GROUP_BLOCK_STYLE = {
  RADIUS: 16,
  TINT_ALPHA_DARK: 0.1,
  TINT_ALPHA_LIGHT: 0.08,
  BORDER_ALPHA: 0.55,
  ICON_X: 16,
  ICON_Y: 15,
  ICON_SIZE: 16,
  TITLE_X: 40,
  TITLE_PAD_RIGHT: 16,
  TITLE_BASELINE: 28,
  TITLE_FONT_SIZE: 13,
  TITLE_FONT_WEIGHT: 600,
  COUNT_X: 16,
  COUNT_BASELINE_FROM_BOTTOM: 20,
  COUNT_FONT_SIZE: 11,
  LINK_STROKE_WIDTH: 1.4,
  LINK_DOT_RADIUS: 3,
  /** Menor número de relações agrupadas para a ligação mostrar contador. */
  COUNTER_MIN: 2,
  COUNTER_PAD_W: 12,
  COUNTER_HEIGHT: 16,
  COUNTER_FONT_SIZE: 10.5,
  COUNTER_BASELINE: 3.8,
  COUNTER_STROKE_WIDTH: 1,
} as const;

/** Rótulo do contador de tabelas do bloco: chaves de tradução (`{}` vira o número). */
export const GROUP_BLOCK_TABLES_LABEL = {
  ONE: '{} tabela',
  MANY: '{} tabelas',
} as const;

/**
 * Recolher/expandir grupos no canvas (#196): rótulos da paleta (chaves de tradução, iguais às do
 * Desktop), ação `data-act` dos botões da etiqueta e do bloco, atalho e textos de ajuda.
 */
export const GROUP_COLLAPSE_UI = {
  LABEL_TOGGLE: 'Grupo: recolher/expandir',
  LABEL_COLLAPSE_ALL: 'Grupos: recolher todos',
  LABEL_EXPAND_ALL: 'Grupos: expandir todos',
  /** `data-act` dos botões de recolher (etiqueta) e expandir (bloco); o grupo vai em `data-group`. */
  ACT_TOGGLE: 'group-toggle',
  KEY_TOGGLE: 'shift-k',
  KEY_EXPAND: 'Enter',
  /** Rótulo acessível do bloco: nome e "N tabelas". */
  BLOCK_LABEL: 'Grupo {} recolhido, {}',
  BLOCK_HINT: 'Grupo {} recolhido · Enter ou duplo clique expande · Shift+K alterna · arraste para mover',
  COLLAPSE_GROUP: 'Recolher grupo {}',
  EXPAND_GROUP: 'Expandir grupo {}',
  GROUPED_LINKS: '{} relações agrupadas',
  LINK_REFUSED: 'Grupo {} recolhido: expanda-o para ligar a uma de suas tabelas',
  /** Tamanho do ícone dos botões de recolher/expandir. */
  BUTTON_ICON: 12,
  /** Afastamento (px) do rótulo de cardinalidade em relação à ponta da ligação única. */
  CARD_LABEL_DX: 11,
  CARD_LABEL_DY: 6,
  /** Largura média de um dígito da fonte mono, em frações do tamanho (selo do contador no canvas). */
  COUNTER_CHAR_W: 0.62,
  /** Opacidade do preenchimento do bloco no minimapa. */
  MINIMAP_FILL_ALPHA_DARK: 0.4,
  MINIMAP_FILL_ALPHA_LIGHT: 0.45,
} as const;

/** Relação por arraste de uma coluna até a coluna de destino (#307), como no Desktop. */
export const LINK_DRAG_UI = {
  /** Dica na barra de status durante o arraste. */
  HINT: 'Relação de {}.{}: solte na coluna de destino',
  /** Aviso quando a soltura cai fora de uma coluna e o destino não tem PK de uma coluna só. */
  NEEDS_COLUMN: '{} não tem PK de uma coluna só: solte a relação numa coluna',
  /** Classe da linha de destino destacada durante o arraste. */
  TARGET_CLASS: 'link-target',
  /** Cartão de tabela e linha de coluna sob o ponteiro. */
  CARD_SELECTOR: '.card[data-table]',
  ROW_SELECTOR: '.row[data-col]',
} as const;

/** Rascunho local (`localStorage`) do documento: demo pública e edições feitas sem conexão com o servidor. */
export const DRAFT = {
  KEY_PREFIX: 'dbml-draft:',
  /** Nome usado na chave quando o host não informa `documentId` nem título. */
  DEFAULT_DOC: 'default',
  VERSION: 1,
  DEBOUNCE_MS: 800,
  /** Teto de caracteres do DBML guardado (o `localStorage` tem cota de ~5 MB por origem). */
  MAX_CHARS: 1_000_000,
  BANNER_ID: 'draft-banner',
  ACT_ATTR: 'data-draft',
  ACT_RESTORE: 'restore',
  ACT_DISCARD: 'discard',
  /** Evento da janela que dispara a gravação imediata do rascunho (fechar ou recarregar a aba). */
  EVENT_PAGE_HIDE: 'pagehide',
} as const;

/** `kind` das opções de rejeição de um pedido de permissão, em ordem de preferência para "Deny". */
export const ACP_DENY_KINDS: readonly string[] = ['reject_once', 'reject_always'];

/** Plano do agente: marcador por status ACP (qualquer outro valor cai em `pending`). */
export const ACP_STATUS = { PENDING: 'pending', IN_PROGRESS: 'in_progress', COMPLETED: 'completed' } as const;
export const ACP_PLAN_MARK: Record<string, string> = {
  [ACP_STATUS.PENDING]: '○',
  [ACP_STATUS.IN_PROGRESS]: '◐',
  [ACP_STATUS.COMPLETED]: '●',
};
/** Id do `<datalist>` com os comandos `/` anunciados pelo agente (liga ao campo do composer). */
export const ACP_COMMANDS_LIST_ID = 'acp-commands';

/** "Reportar problema": formulário de nova issue e ids dos campos que o link preenche (nunca dados do schema). */
export const REPORT_ISSUE = {
  BASE_URL: 'https://github.com/dbmodeling/dbml/issues/new?template=relatar-problema.yml',
  KEY: { VERSION: 'versao', SYSTEM: 'sistema', MODALITY: 'modalidade' },
  MODALITY: 'Web',
  UNKNOWN_SYSTEM: 'unknown',
  WINDOW_TARGET: '_blank',
  WINDOW_FEATURES: 'noopener',
} as const;
