/**
 * Constantes compartilhadas da extensão VS Code (sem strings/números mágicos em TS ou HTML).
 */

import { DIAGRAM_COMMAND, DIAGRAM_PLACEHOLDER_CLASS, DIAGRAM_ROOT_ID, ZOOM_FIT, type ZoomValue } from '../shared/protocol.js';
import type { IntrospectRequest, TlsMode } from './introspect.js';

export const CSP_NONCE_BYTES = 16;
export const HEX_RADIX = 16;
export const HEX_PAD_LEN = 2;
export const HEX_PAD_CHAR = '0';

export const WEBVIEW_HTML_LANG = 'pt-BR';
export const WEBVIEW_TITLE = 'DB Modeling';
export const WEBVIEW_APP_ROOT_ID = DIAGRAM_ROOT_ID;
export const WEBVIEW_DIST_DIR = 'dist';
export const WEBVIEW_WASM_BUNDLE = 'dbml-wasm.bundle.js';
export const WEBVIEW_DIAGRAM_BUNDLE = 'diagram.js';
export const WEBVIEW_PROPERTIES_BUNDLE = 'properties.js';
/** Codicons locais (CSP `font-src` com `cspSource`); o esbuild copia `codicon.css` + `codicon.ttf` para `dist/`. */
export const WEBVIEW_CODICON_STYLE = 'codicon.css';
/** Enquanto `false`, o HTML não referencia um CSS que não existe em `dist/`; definido em `shared/protocol.ts`. */
export { WEBVIEW_CODICONS_BUNDLED } from '../shared/protocol.js';
/** CSS base do webview novo: só variáveis `--vscode-*` (ADR 0012, D4). */
export const WEBVIEW_PLACEHOLDER_PADDING_PX = 16;
export const WEBVIEW_DIAGRAM_BASE_CSS = [
  `html, body, #${WEBVIEW_APP_ROOT_ID} { margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; }`,
  'body { background: var(--vscode-editor-background); color: var(--vscode-foreground);',
  'font-family: var(--vscode-font-family); font-size: var(--vscode-font-size); }',
  `.${DIAGRAM_PLACEHOLDER_CLASS} { padding: ${WEBVIEW_PLACEHOLDER_PADDING_PX}px; color: var(--vscode-descriptionForeground); }`,
].join(' ');

/** Nome da `DiagnosticCollection` do DBML (Problems). */
export const DIAGNOSTIC_COLLECTION_NAME = 'dbmodeling';

/** Comandos da extensão e do VS Code usados pelo texto lado a lado e pela status bar. */
export const COMMAND_ID = {
  OPEN_WORKBENCH: 'dbmodeling.openWorkbench',
  NEW_FILE: 'dbmodeling.newFile',
  OPEN_SAMPLE: 'dbmodeling.openSample',
  REPORT_ISSUE: 'dbmodeling.reportIssue',
  OPEN_CANVAS: 'dbmodeling.openCanvas',
  OPEN_TEXT_BESIDE: 'dbmodeling.openTextBeside',
  SET_ZOOM: 'dbmodeling.setZoom',
  GO_TO_TABLE: 'dbmodeling.goToTable',
  SHOW_SHORTCUTS: 'dbmodeling.showShortcuts',
  OPEN_PROPERTIES: 'dbmodeling.openProperties',
  /** Comando nativo do VS Code que abre o painel Problems. */
  SHOW_PROBLEMS: 'workbench.actions.view.problems',
  OPEN_WITH: 'vscode.openWith',
} as const;

/** Chaves persistidas em `ExtensionContext.globalState`. */
export const GLOBAL_STATE_KEY = {
  /** `true` após a 1ª abertura da extensão avaliar a exibição automática do `sample.dbml`. */
  SAMPLE_SHOWN: 'dbmodeling.sampleShown',
} as const;

/** Segmentos relativos à raiz da extensão para o esquema de exemplo (`media/sample.dbml`). */
export const SAMPLE_MEDIA_PATH = ['media', 'sample.dbml'] as const;

/** Editor de texto padrão do VS Code (`vscode.openWith` com este id abre o `.dbml` como texto). */
export const DEFAULT_TEXT_EDITOR_ID = 'default';

/** Textos do comando "Abrir DB Modeling" (pt-BR). */
export const WORKBENCH_TEXT = {
  PICK_FILE_PLACEHOLDER: 'Qual esquema DBML abrir?',
  NO_FILE_PLACEHOLDER: 'Nenhum esquema DBML encontrado',
  CREATE_NEW: 'Criar novo esquema',
  OPEN_SAMPLE: 'Abrir exemplo',
} as const;

/** Status bar: prioridades (maior = mais à esquerda). O atalho e a validade nunca aparecem juntos. */
export const STATUS_BAR_PRIORITY = {
  LAUNCHER: 100,
  VALIDITY: 100,
  COUNTS: 99,
  ZOOM: 98,
  /** Sala ao vivo (papel + participantes). */
  COLLAB: 97,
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
  DIAGRAM_COMMAND.SAVE_LAYOUT,
];
/** Comandos que, com `id`, recebem um `result` de confirmação. */
export const ACKNOWLEDGED_COMMANDS: readonly string[] = [
  DIAGRAM_COMMAND.APPLY_PATCH,
  DIAGRAM_COMMAND.SAVE_LAYOUT,
  DIAGRAM_COMMAND.EXPORT_FILE,
  DIAGRAM_COMMAND.CLIPBOARD_WRITE,
];

/** Nome mostrado quando o URI do documento não tem último segmento. */
export const DEFAULT_DOCUMENT_TITLE = 'schema.dbml';
/** Erros e avisos do `apply_patch`, comuns ao diagrama e à view Properties (`hostCommands.ts`). */
export const PATCH_TEXT = {
  NO_ACTIVE_DIAGRAM: 'No active diagram',
  STALE_VERSION: (baseVersion: number, currentVersion: number) =>
    `Document version changed (view has ${baseVersion}, current is ${currentVersion}); state resynced, reapply your change`,
  CHANGED_OUTSIDE: 'Document changed outside this editor; reload or reconcile changes',
  EDIT_REJECTED: 'Could not apply edit',
  EDIT_REJECTED_WARNING: (title: string) =>
    `Could not apply the change to ${title}: the editor rejected the edit (is the file read-only?).`,
} as const;

export const TEXT_CHANGE_DEBOUNCE_MS = 80;
export const MAX_SESSION_SELECTION = 500;

/** Agente ACP (ADR 0015): o processo auxiliar `dbml acp-bridge`, a view nativa e os comandos. */
export const AGENT_VIEW_ID = 'dbmodeling.agentView';
/** Chave de contexto: `true` só no extension host Node (o host web não tem processos). */
export const AGENT_CONTEXT_KEY = 'dbmodeling.agentAvailable';
/** Bundle do webview da view do agente (esbuild). */
export const WEBVIEW_AGENT_BUNDLE = 'agent.js';
export const AGENT_COMMAND_ID = {
  SHOW: 'dbmodeling.agent.show',
  CONNECT: 'dbmodeling.agent.connect',
  CANCEL: 'dbmodeling.agent.cancel',
  DISCONNECT: 'dbmodeling.agent.disconnect',
  AUTHENTICATE: 'dbmodeling.agent.authenticate',
} as const;
export const AGENT_BRIDGE = {
  SUBCOMMAND: 'acp-bridge',
  ROOT_FLAG: '--root',
  /** Pasta do `.vsix` por plataforma: `bin/<plataforma>-<arquitetura>/dbml[.exe]`. */
  BIN_DIR: 'bin',
  EXECUTABLE: 'dbml',
  WINDOWS_EXECUTABLE: 'dbml.exe',
  WINDOWS_PLATFORM: 'win32',
  /** Depois do fim do stdin o bridge leva até 5 s para encerrar o agente; só então é morto. */
  KILL_GRACE_MS: 7_000,
  /** Teto de uma linha do stdout (um arquivo de até 4 MiB escapado em JSON cabe com folga). */
  MAX_LINE_CHARS: 32 * 1024 * 1024,
  /** Quanto do stderr aparece na mensagem quando o processo cai. */
  STDERR_TAIL_CHARS: 2_000,
  NEWLINE: '\n',
} as const;
/** Canal de saída do agente: stderr do `dbml acp-bridge` e do agente. */
export const AGENT_OUTPUT_CHANNEL_NAME = 'DB Modeling: Agente';
/** Rótulo de `DiagnosticSeverity` (0 a 3) no contexto enviado ao agente. */
export const AGENT_SEVERITY_LABELS: readonly string[] = ['error', 'warning', 'info', 'hint'];
/** Esquema dos documentos que o agente alcança (o `acp-bridge` roda onde está o arquivo). */
export const AGENT_FILE_SCHEME = 'file';
/** Textos do host do agente (pt-BR). */
export const AGENT_TEXT = {
  VIEW_TITLE: 'Agente',
  PICK_AGENT: 'Qual agente conectar?',
  PICK_AUTH: 'Como autenticar o agente?',
  NO_AGENTS: 'Nenhum agente listado ainda. Tente de novo em instantes.',
  NO_AUTH: 'O agente não pediu autenticação.',
  UNKNOWN_AGENT: 'Esse agente não está na lista descoberta pelo DB Modeling.',
  NOT_RUNNING: 'O processo do agente não está rodando.',
  EXITED: (code: number | null, tail: string) =>
    `O processo do agente terminou (código ${code ?? 'desconhecido'}).${tail ? ` ${tail}` : ''}`,
  WRITE_REFUSED: 'O VS Code recusou a edição do agente.',
} as const;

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

/** Ids das views da extensão (iguais aos de `package.json`). */
export const VIEW_ID = {
  SCHEMA: 'dbmodeling.schemaView',
  RELATIONSHIPS: 'dbmodeling.relationshipsView',
  /** Diagnósticos do documento ativo (Problems no container DB Modeling). */
  PROBLEMS: 'dbmodeling.problemsView',
  /** Conexões salvas pelo fluxo "Conectar ao banco". */
  CONNECTIONS: 'dbmodeling.connectionsView',
  /** View Properties (fase 2, ticket 13). */
  PROPERTIES: 'dbmodeling.propertiesView',
  /** Participantes da sala ao vivo (ADR 0013). */
  PARTICIPANTS: 'dbmodeling.participantsView',
} as const;

/** Comandos das views nativas. */
export const TREE_COMMAND = {
  NEW_TABLE: 'dbmodeling.newTable',
  FILTER_SCHEMA: 'dbmodeling.filterSchema',
} as const;

/** Comandos de conexões salvas e grupos (view Connections, menu de contexto e palette). */
export const SAVED_CONNECTION_COMMAND = {
  NEW_CONNECTION: 'dbmodeling.newConnection',
  CONNECT_TO_SAVED: 'dbmodeling.connectToSaved',
  SAVE_CURRENT_CONNECTION: 'dbmodeling.saveCurrentConnection',
  REIMPORT_FROM_ORIGIN: 'dbmodeling.reimportFromOrigin',
  EDIT_CONNECTION: 'dbmodeling.editConnection',
  RENAME_CONNECTION: 'dbmodeling.renameConnection',
  MOVE_TO_GROUP: 'dbmodeling.moveConnectionToGroup',
  DUPLICATE_CONNECTION: 'dbmodeling.duplicateConnection',
  COPY_CONNECTION_STRING: 'dbmodeling.copyConnectionString',
  DELETE_CONNECTION: 'dbmodeling.deleteConnection',
  NEW_GROUP: 'dbmodeling.newConnectionGroup',
  RENAME_GROUP: 'dbmodeling.renameConnectionGroup',
  DELETE_GROUP: 'dbmodeling.deleteConnectionGroup',
  UNDO_CONNECTIONS: 'dbmodeling.undoConnections',
} as const;

/** Comandos internos do VS Code usados pelas views e menus. */
export const BUILTIN_COMMAND = {
  SET_CONTEXT: 'setContext',
  /** Abre o filtro (find widget) da árvore que está com o foco. */
  LIST_FIND: 'list.find',
  /** Abre o editor de atalhos do VS Code já filtrado. */
  OPEN_KEYBINDINGS: 'workbench.action.openGlobalKeybindings',
  focusView: (viewId: string) => `${viewId}.focus`,
  /** Devolve o foco ao editor ativo (usado depois de abrir uma view só para mostrá-la). */
  FOCUS_ACTIVE_EDITOR_GROUP: 'workbench.action.focusActiveEditorGroup',
} as const;

/** Filtro aplicado ao abrir os atalhos de teclado da extensão. */
export const SHORTCUTS_FILTER = 'DB Modeling';

/** Context keys do workbench (usadas em `when` do `package.json`). */
export const CONTEXT_KEY = {
  DIAGRAM_ACTIVE: 'dbmodeling.diagramActive',
} as const;

/** Cláusulas `when` espelhadas no `package.json` (menus e keybindings). */
export const WHEN_CLAUSE = {
  ACTIVE_DIAGRAM_EDITOR: 'activeCustomEditorId == dbmodeling.editor',
  DIAGRAM_ACTIVE: 'dbmodeling.diagramActive',
  DBML_RESOURCE: 'resourceExtname == .dbml',
  VIEW_SCHEMA_ACTIVE: 'view == dbmodeling.schemaView && dbmodeling.diagramActive',
  CONNECTIONS_VIEW_ITEM: 'focusedView == dbmodeling.connectionsView && viewItem == savedConnection',
  CONNECTIONS_VIEW_GROUP: 'focusedView == dbmodeling.connectionsView && viewItem == savedConnectionGroup',
  GLOBAL_NON_TERMINAL: '!terminalFocus',
} as const;

/** Comandos de ação do diagrama (`dbmodeling.<acao>` → `run_action` no webview). */
export const DIAGRAM_ACTION_COMMAND = {
  SELECT_TOOL: 'dbmodeling.selectTool',
  HAND_TOOL: 'dbmodeling.handTool',
  NEW_TABLE: TREE_COMMAND.NEW_TABLE,
  NEW_ENUM: 'dbmodeling.newEnum',
  GROUP_SELECTION: 'dbmodeling.groupSelection',
  DELETE_SELECTION: 'dbmodeling.deleteSelection',
  RELAYOUT: 'dbmodeling.relayout',
  FOCUS_MODE: 'dbmodeling.focusMode',
  TOGGLE_LINEAGE: 'dbmodeling.toggleLineage',
  ZOOM_OUT: 'dbmodeling.zoomOut',
  ZOOM_IN: 'dbmodeling.zoomIn',
  ZOOM_FIT: 'dbmodeling.zoomFit',
  ZOOM_TO_SELECTION: 'dbmodeling.zoomToSelection',
  COPY: 'dbmodeling.copyTables',
  CUT: 'dbmodeling.cutTables',
  PASTE: 'dbmodeling.pasteTables',
  DUPLICATE: 'dbmodeling.duplicateTables',
  SELECT_ALL: 'dbmodeling.selectAllTables',
  RENAME_SELECTION: 'dbmodeling.renameSelection',
  UNGROUP_SELECTION: 'dbmodeling.ungroupSelection',
  ALIGN_LEFT: 'dbmodeling.alignLeft',
  ALIGN_CENTER_X: 'dbmodeling.alignCenterX',
  ALIGN_RIGHT: 'dbmodeling.alignRight',
  ALIGN_TOP: 'dbmodeling.alignTop',
  ALIGN_CENTER_Y: 'dbmodeling.alignCenterY',
  ALIGN_BOTTOM: 'dbmodeling.alignBottom',
  DISTRIBUTE_X: 'dbmodeling.distributeX',
  DISTRIBUTE_Y: 'dbmodeling.distributeY',
  TOGGLE_CARD_DETAIL: 'dbmodeling.toggleCardDetail',
  TOGGLE_ALL_CARD_DETAIL: 'dbmodeling.toggleAllCardDetail',
  TOGGLE_GROUP_COLLAPSE: 'dbmodeling.toggleGroupCollapse',
  COLLAPSE_ALL_GROUPS: 'dbmodeling.collapseAllGroups',
  EXPAND_ALL_GROUPS: 'dbmodeling.expandAllGroups',
} as const;

/** Textos do QuickPick "Ir para tabela…" (pt-BR). */
export const GO_TO_TABLE_TEXT = {
  PLACEHOLDER: 'Ir para tabela…',
  NO_ACTIVE_DIAGRAM: 'Abra um diagrama DBML para navegar entre tabelas.',
  NO_TABLES: 'Este diagrama ainda não tem tabelas.',
  columnsCount: (count: number) => `${count} ${count === 1 ? 'coluna' : 'colunas'}`,
} as const;

/** Ids das ações do canvas (`run_action`); definidos em `shared/protocol.ts`, fonte única com o webview. */
export { ACTION_ID } from '../shared/protocol.js';

/** Nós das árvores Schema, Relationships, Problems e Connections. */
export const TREE_NODE_KIND = {
  GROUP: 'group',
  TABLE: 'table',
  ENUMS_FOLDER: 'enums',
  ENUM: 'enum',
  REF: 'ref',
  PROBLEM: 'problem',
  CONNECTION: 'connection',
  CONNECTION_GROUP: 'connectionGroup',
  UNGROUPED: 'ungrouped',
} as const;
export type TreeNodeKind = (typeof TREE_NODE_KIND)[keyof typeof TREE_NODE_KIND];

/** Separador dos ids de nó (`<tipo>:<nome>`); o id estável mantém o estado expandido entre atualizações. */
export const TREE_NODE_ID_SEPARATOR = ':';
export const ENUMS_FOLDER_LABEL = 'Enums';
export { REF_ARROW, REF_COLUMNS_JOIN, REF_END_SEPARATOR } from '../shared/outline.js';

/** Ícones (codicons) dos nós das árvores. */
export const TREE_ICON = {
  [TREE_NODE_KIND.GROUP]: 'symbol-namespace',
  [TREE_NODE_KIND.TABLE]: 'table',
  [TREE_NODE_KIND.ENUMS_FOLDER]: 'symbol-enum',
  [TREE_NODE_KIND.ENUM]: 'symbol-enum-member',
  [TREE_NODE_KIND.REF]: 'references',
  [TREE_NODE_KIND.PROBLEM]: 'info',
  [TREE_NODE_KIND.CONNECTION]: 'database',
  [TREE_NODE_KIND.CONNECTION_GROUP]: 'folder',
  [TREE_NODE_KIND.UNGROUPED]: 'folder',
  CONNECTION_LOCKED: 'lock',
  WARNING: 'warning',
} as const;

/** Severidade de um diagnóstico (a mesma do `DiagnosticMessage`/`vscode.DiagnosticSeverity`, em texto). */
export const PROBLEM_SEVERITY = {
  ERROR: 'error',
  WARNING: 'warning',
  INFO: 'info',
} as const;
export type ProblemSeverity = (typeof PROBLEM_SEVERITY)[keyof typeof PROBLEM_SEVERITY];

/** Ícones (codicons) dos nós de problema, por severidade. */
export const PROBLEM_ICON: Readonly<Record<ProblemSeverity, string>> = {
  [PROBLEM_SEVERITY.ERROR]: 'error',
  [PROBLEM_SEVERITY.WARNING]: 'warning',
  [PROBLEM_SEVERITY.INFO]: 'info',
};

/** `contextValue` dos itens, usado nos `when` de `view/item/context` do `package.json`. */
export const TREE_CONTEXT_VALUE = {
  CONNECTION: 'savedConnection',
  CONNECTION_GROUP: 'savedConnectionGroup',
  UNGROUPED: 'savedConnectionUngrouped',
} as const;

const plural = (count: number, one: string, many: string): string => `${count} ${count === 1 ? one : many}`;

/** Textos das árvores (pt-BR). */
export const TREE_TEXT = {
  tables: (count: number) => plural(count, 'tabela', 'tabelas'),
  columns: (count: number) => plural(count, 'coluna', 'colunas'),
  values: (count: number) => plural(count, 'valor', 'valores'),
  /** Linha 1-based do problema. */
  problemLine: (line: number) => `linha ${line}`,
  CONNECTION_INVALID: 'string de conexão inválida',
  FORGET_CONFIRM: (label: string) => `Esquecer a conexão salva de ${label}?`,
  FORGET_ACTION: 'Esquecer',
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

// --- Fluxos nativos: importar SQL, conectar ao banco e exportar (ticket 11) -------------------------

export const NATIVE_FLOW_COMMAND = {
  IMPORT_SQL: 'dbmodeling.importSql',
  CONNECT_DATABASE: 'dbmodeling.connectDatabase',
  COMPARE_DATABASE: 'dbmodeling.compareDatabase',
  GENERATE_MIGRATION: 'dbmodeling.generateMigration',
  EXPORT: 'dbmodeling.export',
  EXPORT_IMAGE: 'dbmodeling.exportImage',
  EXPORT_DBML: 'dbmodeling.exportDbml',
  EXPORT_CODE: 'dbmodeling.exportCode',
} as const;

/** Comandos da sala ao vivo (palette, status bar e view Participantes). */
export const COLLAB_COMMAND = {
  HOST_RELAY: 'dbmodeling.collab.hostRelay',
  HOST_LAN: 'dbmodeling.collab.hostLan',
  JOIN: 'dbmodeling.collab.join',
  COPY_EDITOR_LINK: 'dbmodeling.collab.copyEditorLink',
  COPY_VIEWER_LINK: 'dbmodeling.collab.copyViewerLink',
  LEAVE: 'dbmodeling.collab.leave',
  FOLLOW: 'dbmodeling.collab.follow',
  SHOW_ACTIONS: 'dbmodeling.collab.showActions',
  /** Hospeda uma Sala P2P (com relay de sinalização ou direta); sem argumento pergunta a variante. */
  HOST_P2P: 'dbmodeling.collab.hostP2p',
  TOGGLE_P2P: 'dbmodeling.collab.toggleP2p',
  FORCE_RELAY: 'dbmodeling.collab.forceRelay',
  INVITE_DIRECT: 'dbmodeling.collab.inviteDirect',
  ACCEPT_ANSWER: 'dbmodeling.collab.acceptAnswer',
} as const;

/** Variantes da Sala P2P (argumento de `COLLAB_COMMAND.HOST_P2P`). */
export const COLLAB_P2P_VARIANT = {
  RELAY: 'relay',
  DIRECT: 'direct',
} as const;
export type CollabP2pVariant = (typeof COLLAB_P2P_VARIANT)[keyof typeof COLLAB_P2P_VARIANT];

/** Todos os comandos `dbmodeling.*` contribuídos em `package.json` (fonte única para teste de consistência). */
export const MANIFEST_COMMAND_IDS: readonly string[] = [
  COMMAND_ID.OPEN_WORKBENCH,
  COMMAND_ID.NEW_FILE,
  COMMAND_ID.OPEN_SAMPLE,
  COMMAND_ID.REPORT_ISSUE,
  COMMAND_ID.OPEN_CANVAS,
  COMMAND_ID.OPEN_TEXT_BESIDE,
  COMMAND_ID.SET_ZOOM,
  COMMAND_ID.GO_TO_TABLE,
  COMMAND_ID.SHOW_SHORTCUTS,
  COMMAND_ID.OPEN_PROPERTIES,
  TREE_COMMAND.FILTER_SCHEMA,
  ...Object.values(SAVED_CONNECTION_COMMAND),
  ...Object.values(DIAGRAM_ACTION_COMMAND),
  NATIVE_FLOW_COMMAND.IMPORT_SQL,
  NATIVE_FLOW_COMMAND.CONNECT_DATABASE,
  NATIVE_FLOW_COMMAND.COMPARE_DATABASE,
  NATIVE_FLOW_COMMAND.GENERATE_MIGRATION,
  NATIVE_FLOW_COMMAND.EXPORT,
  NATIVE_FLOW_COMMAND.EXPORT_IMAGE,
  NATIVE_FLOW_COMMAND.EXPORT_DBML,
  NATIVE_FLOW_COMMAND.EXPORT_CODE,
  ...Object.values(COLLAB_COMMAND),
  ...Object.values(AGENT_COMMAND_ID),
];

/** `viewType` do editor de diagrama (igual ao `customEditors` do `package.json`). */
export const DIAGRAM_EDITOR_VIEW_TYPE = 'dbmodeling.editor';

/** Configuração `dbmodeling.defaultEditor`: como um `.dbml` abre. */
export const DEFAULT_EDITOR_CONFIG = {
  SECTION: 'dbmodeling',
  KEY: 'defaultEditor',
  /** Chave completa, a mesma do `package.json` e do `affectsConfiguration`. */
  FULL_KEY: 'dbmodeling.defaultEditor',
} as const;
export const DEFAULT_EDITOR_MODE = {
  /** Só o texto: o diagrama é aberto pelo botão da barra de título. */
  TEXT: 'text',
  /** Só o diagrama (grava `workbench.editorAssociations`). */
  CANVAS: 'canvas',
  /** Texto e diagrama em duas abas do mesmo grupo, o texto fica ativo (padrão do manifesto). */
  BOTH: 'both',
} as const;
export type DefaultEditorMode = (typeof DEFAULT_EDITOR_MODE)[keyof typeof DEFAULT_EDITOR_MODE];
/** Extensão dos arquivos que o diagrama abre. */
export const DBML_EXTENSION = '.dbml';
/** Esquemas de URI em que o modo "both" abre o diagrama (fora diffs do git, saídas e afins). */
/** Esquema de documentos sem arquivo: não têm sidecar no disco. */
export const UNTITLED_SCHEME = 'untitled';
export const OPEN_BOTH_URI_SCHEMES: readonly string[] = ['file', UNTITLED_SCHEME, 'vscode-vfs'];
/** Meio do nome do arquivo temporário usado na gravação atômica. */
export const TEMP_FILE_INFIX = '.tmp-';

/** Comandos internos do VS Code e ids que os fluxos usam. */
export const NATIVE_FLOW_BUILTIN = {
  MANAGE_TRUST: 'workbench.trust.manage',
  /** Linguagem do documento novo criado pelos fluxos. */
  SQL_LANGUAGE_ID: 'sql',
  DBML_LANGUAGE_ID: 'dbml',
} as const;

/** Dialetos SQL (importar DDL e exportar DDL): os mesmos do núcleo Wasm. */
export const SQL_DIALECT = {
  POSTGRES: 'postgres',
  MYSQL: 'mysql',
  SQLITE: 'sqlite',
  SQLSERVER: 'sqlserver',
  ORACLE: 'oracle',
} as const;
export type SqlDialect = (typeof SQL_DIALECT)[keyof typeof SQL_DIALECT];
export const SQL_DIALECT_LABEL: Readonly<Record<SqlDialect, string>> = {
  [SQL_DIALECT.POSTGRES]: 'PostgreSQL',
  [SQL_DIALECT.MYSQL]: 'MySQL',
  [SQL_DIALECT.SQLITE]: 'SQLite',
  [SQL_DIALECT.SQLSERVER]: 'SQL Server',
  [SQL_DIALECT.ORACLE]: 'Oracle',
};
export const SQL_DIALECTS: readonly SqlDialect[] = Object.values(SQL_DIALECT);

/** Bancos que a CLI sabe introspectar (`IntrospectRequest.dialect`). */
export const DB_DIALECTS: readonly IntrospectRequest['dialect'][] = [
  SQL_DIALECT.POSTGRES,
  SQL_DIALECT.MYSQL,
  SQL_DIALECT.SQLSERVER,
  SQL_DIALECT.SQLITE,
];

/** Bancos com string de conexão guardável no `SecretStorage` (SQLite é só um arquivo, sem segredo). */
export const SAVEABLE_DIALECTS: readonly IntrospectRequest['dialect'][] = DB_DIALECTS.filter((d) => d !== SQL_DIALECT.SQLITE);

/** Portas padrão dos SGBDs de rede. */
export const DEFAULT_DB_PORT: Readonly<Record<string, number>> = {
  postgres: 5432,
  mysql: 3306,
  sqlserver: 1433,
};

/** Esquemas de URL aceitos na string de conexão, por banco. */
export const CONNECTION_URL_SCHEMES: Readonly<Record<IntrospectRequest['dialect'], readonly string[]>> = {
  [SQL_DIALECT.POSTGRES]: ['postgres:', 'postgresql:'],
  [SQL_DIALECT.MYSQL]: ['mysql:'],
  [SQL_DIALECT.SQLSERVER]: ['sqlserver:', 'mssql:'],
  [SQL_DIALECT.SQLITE]: [],
};
export const CONNECTION_STRING_EXAMPLE: Readonly<Record<IntrospectRequest['dialect'], string>> = {
  [SQL_DIALECT.POSTGRES]: 'postgres://usuario:senha@localhost:5432/banco',
  [SQL_DIALECT.MYSQL]: 'mysql://usuario:senha@localhost:3306/banco',
  [SQL_DIALECT.SQLSERVER]: 'sqlserver://usuario:senha@localhost:1433/banco',
  [SQL_DIALECT.SQLITE]: '',
};
/** Chave do `SecretStorage` da conexão guardada (por `id` novo ou `dialect` legado). */
export const CONNECTION_SECRET_KEY_PREFIX = 'dbmodeling.connection.';
/** Texto que substitui segredos em mensagens de erro e no canal de saída. */
export const REDACTED = '***';

/** Persistência das conexões salvas em `globalState` (uma chave por entrada + índice, sem `setKeysForSync`). */
export const SAVED_CONNECTIONS_STORAGE = {
  VERSION: 1,
  INITIAL_REV: 1,
  CONN_KEY_PREFIX: 'conn:',
  GROUP_KEY_PREFIX: 'group:',
  INDEX_KEY: 'dbmodeling.savedConnections.index',
  LEGACY_ID_PREFIX: 'legacy-',
  MAX_UNDO_STACK: 50,
  BIND_FIELD_SEPARATOR: '|',
  SHA256_ALGORITHM: 'SHA-256',
  HASH_HEX_PAD_LEN: 2,
  HASH_HEX_PAD_CHAR: '0',
  HASH_HEX_RADIX: 16,
  CONNECTIONS_TREE_MIME_TYPE: 'application/vnd.code.tree.dbmodeling.connectionsView',
} as const;

/** Regras de detecção de host local e TLS fraco (paridade com `db_introspect::saved::weak_tls`). */
export const WEAK_TLS_RULES = {
  UNIX_SOCKET_PREFIX: '/',
  LOCALHOST: 'localhost',
  IPV6_LOOPBACK_SHORT: '::1',
  IPV6_LOOPBACK_FULL: '0:0:0:0:0:0:0:1',
  IPV4_LOOPBACK_RE: /^127\.(?:25[0-5]|2[0-4]\d|[01]?\d\d?)\.(?:25[0-5]|2[0-4]\d|[01]?\d\d?)\.(?:25[0-5]|2[0-4]\d|[01]?\d\d?)$/,
} as const;

/** Prefixos de idioma suportados na UI da extensão. */
export const LOCALE_PREFIX_PT = 'pt';

/** Ações de escolha em QuickPicks de conexões salvas. */
export const SAVED_PICK_CHOICE = {
  SAVE: 'save',
  SAVE_AS_NEW: 'saveAsNew',
  NEW_GROUP: 'newGroup',
  UNGROUPED: 'ungrouped',
  SAVE_PASSWORD_YES: 'savePasswordYes',
  SAVE_PASSWORD_NO: 'savePasswordNo',
  OPEN_EXISTING: 'openExisting',
  CONTINUE_ANYWAY: 'continueAnyway',
  ENTER_NEW_CONNECTION: 'enterNew',
} as const;

/** Textos localizados de conexões salvas, grupos, TLS fraco e recuperação de senha (D10 + tickets 09/12/14/17). */
export interface SavedConnectionsText {
  readonly panelEmpty: string;
  readonly panelNew: string;
  readonly groupNone: string;
  readonly groupNew: string;
  readonly itemInUse: string;
  readonly itemWeakTls: string;
  readonly itemPasswordSaved: string;
  readonly itemNoPassword: string;
  readonly dlgName: string;
  readonly dlgNamePlaceholder: (suggested: string) => string;
  readonly dlgGroup: string;
  readonly dlgSavePw: string;
  readonly dlgSavePwYes: string;
  readonly dlgSavePwNo: string;
  readonly dlgSave: string;
  readonly dlgSaveAsNew: string;
  readonly dlgSaveModePlaceholder: string;
  readonly dlgSaved: (groupName: string) => string;
  readonly dlgEditTitle: (name: string) => string;
  readonly toastSaveAfter: (name: string) => string;
  readonly toastSaveAction: string;
  readonly toastDeleted: (name: string) => string;
  readonly toastGroupDeleted: (groupName: string, movedCount: number) => string;
  readonly toastUndo: string;
  readonly undoNothing: string;
  readonly undoConflict: string;
  readonly actConnectTo: string;
  readonly actSaveCurrent: string;
  readonly actMoveTo: string;
  readonly errVault: string;
  readonly errPwMissing: string;
  readonly errPwUpdate: string;
  readonly errTargetChanged: string;
  readonly warnDup: (name: string) => string;
  readonly warnDupOpen: string;
  readonly warnDupContinue: string;
  readonly warnNameRepeat: (name: string) => string;
  readonly warnWeakTlsIndicator: string;
  readonly warnWeakTlsSave: string;
  readonly warnWeakTlsConnect: (name: string, host: string) => string;
  readonly warnWeakTlsConfirmAction: string;
  readonly pickConnectionPlaceholder: string;
  readonly pickGroupPlaceholder: string;
  readonly promptRenameConnection: string;
  readonly promptNewGroup: string;
  readonly promptRenameGroup: string;
  readonly promptPasswordFor: (name: string) => string;
  readonly promptNewPasswordFor: (name: string) => string;
  readonly updateSavedPasswordYes: string;
  readonly updateSavedPasswordNo: string;
  readonly authFailedEnterPassword: string;
  readonly copiedMasked: string;
  readonly noCurrentOrigin: string;
  readonly originMissing: string;
  readonly originChanged: (name: string) => string;
  readonly originContinue: string;
  readonly noActiveDiagram: string;
}

export const SAVED_CONN_TEXT_PT: SavedConnectionsText = {
  panelEmpty: 'Nenhuma conexão salva ainda.',
  panelNew: 'Nova conexão',
  groupNone: 'Sem grupo',
  groupNew: 'Novo grupo…',
  itemInUse: 'em uso',
  itemWeakTls: 'TLS fraco',
  itemPasswordSaved: 'Senha salva no cofre',
  itemNoPassword: 'Senha não salva',
  dlgName: 'Nome da conexão',
  dlgNamePlaceholder: (suggested) => `Sugestão: ${suggested} (deixe vazio para usar)`,
  dlgGroup: 'Grupo',
  dlgSavePw: 'Salvar senha no cofre do sistema?',
  dlgSavePwYes: 'Salvar senha no cofre do sistema',
  dlgSavePwNo: 'Não salvar senha',
  dlgSave: 'Salvar',
  dlgSaveAsNew: 'Salvar como nova',
  dlgSaveModePlaceholder: 'Como deseja salvar as alterações?',
  dlgSaved: (groupName) => `Salvo em ${groupName}`,
  dlgEditTitle: (name) => `Editar conexão · ${name}`,
  toastSaveAfter: (name) => `Conectado a ${name}. Salvar conexão?`,
  toastSaveAction: 'Salvar',
  toastDeleted: (name) => `Conexão ${name} apagada`,
  toastGroupDeleted: (groupName, movedCount) => `Grupo ${groupName} apagado · ${movedCount} conexões em Sem grupo`,
  toastUndo: 'Desfazer',
  undoNothing: 'Nenhuma ação de conexões para desfazer.',
  undoConflict: 'A conexão foi alterada em outro lugar; não foi possível desfazer.',
  actConnectTo: 'Conectar a…',
  actSaveCurrent: 'Salvar conexão atual',
  actMoveTo: 'Mover para grupo…',
  errVault: 'Cofre de senhas do sistema indisponível',
  errPwMissing: 'Senha salva não encontrada no cofre',
  errPwUpdate: 'Atualizar senha salva',
  errTargetChanged: 'O destino mudou desde que a senha foi salva',
  warnDup: (name) => `Já existe "${name}" com estes dados`,
  warnDupOpen: 'Abrir',
  warnDupContinue: 'Continuar mesmo assim',
  warnNameRepeat: (name) => `Já existe "${name}" neste grupo`,
  warnWeakTlsIndicator: 'TLS fraco em host remoto',
  warnWeakTlsSave: 'Atenção: esta conexão remota usa TLS fraco (sem verificação ou sem criptografia). Quem confirmar assume o risco.',
  warnWeakTlsConnect: (name, host) =>
    `A conexão "${name}" (${host}) usa TLS fraco em host remoto; a senha pode trafegar sem verificação ou em texto claro. Conectar mesmo assim?`,
  warnWeakTlsConfirmAction: 'Conectar mesmo assim',
  pickConnectionPlaceholder: 'Escolha uma conexão salva',
  pickGroupPlaceholder: 'Escolha o grupo',
  promptRenameConnection: 'Novo nome da conexão',
  promptNewGroup: 'Nome do novo grupo',
  promptRenameGroup: 'Novo nome do grupo',
  promptPasswordFor: (name) => `Senha para ${name}`,
  promptNewPasswordFor: (name) => `Nova senha para ${name}`,
  updateSavedPasswordYes: 'Atualizar senha salva',
  updateSavedPasswordNo: 'Usar só desta vez',
  authFailedEnterPassword: 'Informar nova senha',
  copiedMasked: 'String de conexão mascarada copiada.',
  noCurrentOrigin: 'O diagrama ativo não possui conexão de origem não salva.',
  originMissing: 'A conexão de origem deste documento foi apagada.',
  originChanged: (name) => `A conexão "${name}" foi alterada desde a última importação. Continuar?`,
  originContinue: 'Continuar',
  noActiveDiagram: 'Abra um diagrama DBML primeiro.',
};

export const SAVED_CONN_TEXT_EN: SavedConnectionsText = {
  panelEmpty: 'No saved connections yet.',
  panelNew: 'New connection',
  groupNone: 'Ungrouped',
  groupNew: 'New group…',
  itemInUse: 'in use',
  itemWeakTls: 'weak TLS',
  itemPasswordSaved: 'Password saved in keychain',
  itemNoPassword: 'Password not saved',
  dlgName: 'Connection name',
  dlgNamePlaceholder: (suggested) => `Suggested: ${suggested} (leave empty to use)`,
  dlgGroup: 'Group',
  dlgSavePw: 'Save password in system keychain?',
  dlgSavePwYes: 'Save password in system keychain',
  dlgSavePwNo: 'Do not save password',
  dlgSave: 'Save',
  dlgSaveAsNew: 'Save as new',
  dlgSaveModePlaceholder: 'How do you want to save changes?',
  dlgSaved: (groupName) => `Saved to ${groupName}`,
  dlgEditTitle: (name) => `Edit connection · ${name}`,
  toastSaveAfter: (name) => `Connected to ${name}. Save connection?`,
  toastSaveAction: 'Save',
  toastDeleted: (name) => `Connection ${name} deleted`,
  toastGroupDeleted: (groupName, movedCount) => `Group ${groupName} deleted · ${movedCount} connections moved to Ungrouped`,
  toastUndo: 'Undo',
  undoNothing: 'Nothing to undo in connections.',
  undoConflict: 'The connection changed elsewhere; could not undo.',
  actConnectTo: 'Connect to…',
  actSaveCurrent: 'Save current connection',
  actMoveTo: 'Move to group…',
  errVault: 'System keychain unavailable',
  errPwMissing: 'Saved password not found in keychain',
  errPwUpdate: 'Update saved password',
  errTargetChanged: 'Connection target changed since the password was saved',
  warnDup: (name) => `"${name}" already uses these details`,
  warnDupOpen: 'Open',
  warnDupContinue: 'Continue anyway',
  warnNameRepeat: (name) => `"${name}" already exists in this group`,
  warnWeakTlsIndicator: 'Weak TLS on remote host',
  warnWeakTlsSave: 'Warning: this remote connection uses weak TLS (unverified or unencrypted). Connecting assumes the risk.',
  warnWeakTlsConnect: (name, host) =>
    `Connection "${name}" (${host}) uses weak TLS on a remote host; credentials may be exposed. Connect anyway?`,
  warnWeakTlsConfirmAction: 'Connect anyway',
  pickConnectionPlaceholder: 'Choose a saved connection',
  pickGroupPlaceholder: 'Choose a group',
  promptRenameConnection: 'New connection name',
  promptNewGroup: 'New group name',
  promptRenameGroup: 'New group name',
  promptPasswordFor: (name) => `Password for ${name}`,
  promptNewPasswordFor: (name) => `New password for ${name}`,
  updateSavedPasswordYes: 'Update saved password',
  updateSavedPasswordNo: 'Use this time only',
  authFailedEnterPassword: 'Enter new password',
  copiedMasked: 'Masked connection string copied.',
  noCurrentOrigin: 'The active diagram has no unsaved origin connection.',
  originMissing: 'The origin connection for this document was deleted.',
  originChanged: (name) => `Connection "${name}" changed since the last import. Continue?`,
  originContinue: 'Continue',
  noActiveDiagram: 'Open a DBML diagram first.',
};

/** Devolve os textos de conexões salvas no idioma do VS Code (`pt-*` → pt-BR, senão inglês). */
export function savedConnectionsText(language?: string): SavedConnectionsText {
  return language?.toLowerCase().startsWith(LOCALE_PREFIX_PT) ? SAVED_CONN_TEXT_PT : SAVED_CONN_TEXT_EN;
}

/** Link da CLI `dbml` avulsa (release mais recente); definido em `shared/cli.ts`, fonte única com o webview do agente. */
export { CLI_DOWNLOAD_URL } from '../shared/cli.js';

/** Aviso quando a CLI `dbml` não é encontrada (conexão com banco, relay, agente), no idioma do VS Code. */
export interface CliMissingText {
  MESSAGE: string;
  DOWNLOAD: string;
}
export const CLI_MISSING_TEXT_PT: CliMissingText = {
  MESSAGE:
    'A CLI `dbml` não foi encontrada. Ela vem no app DB Modeling Desktop ou como download avulso na página da release mais recente. Instale e deixe o `dbml` no PATH (ou ajuste "dbmodeling.cliPath").',
  DOWNLOAD: 'Baixar a CLI',
};
export const CLI_MISSING_TEXT_EN: CliMissingText = {
  MESSAGE:
    'The `dbml` CLI was not found. It ships with the DB Modeling desktop app or as a standalone download on the latest release page. Install it and keep `dbml` on your PATH (or set "dbmodeling.cliPath").',
  DOWNLOAD: 'Download the CLI',
};
export function cliMissingText(language?: string): CliMissingText {
  return language?.toLowerCase().startsWith(LOCALE_PREFIX_PT) ? CLI_MISSING_TEXT_PT : CLI_MISSING_TEXT_EN;
}

/** Formatos do comando Exportar. */
export const EXPORT_FORMAT = {
  DBML: 'dbml',
  SQL: 'sql',
  MERMAID: 'mermaid',
  PNG: 'png',
  JPEG: 'jpeg',
  SVG: 'svg',
} as const;
export type ExportFormat = (typeof EXPORT_FORMAT)[keyof typeof EXPORT_FORMAT];

export interface ExportFormatInfo {
  id: ExportFormat;
  label: string;
  description: string;
  /** Extensão do arquivo, sem ponto. */
  extension: string;
  /** Nome do filtro do `showSaveDialog`. */
  filterName: string;
}
export const EXPORT_FORMAT_INFO: readonly ExportFormatInfo[] = [
  { id: EXPORT_FORMAT.DBML, label: 'DBML', description: 'Texto do esquema', extension: 'dbml', filterName: 'DBML' },
  { id: EXPORT_FORMAT.SQL, label: 'SQL', description: 'DDL no dialeto escolhido', extension: 'sql', filterName: 'SQL' },
  { id: EXPORT_FORMAT.MERMAID, label: 'Mermaid', description: 'Diagrama erDiagram', extension: 'mmd', filterName: 'Mermaid' },
  { id: EXPORT_FORMAT.PNG, label: 'PNG', description: 'Imagem do diagrama', extension: 'png', filterName: 'PNG' },
  { id: EXPORT_FORMAT.JPEG, label: 'JPEG', description: 'Imagem do diagrama', extension: 'jpg', filterName: 'JPEG' },
  { id: EXPORT_FORMAT.SVG, label: 'SVG', description: 'Imagem vetorial do diagrama', extension: 'svg', filterName: 'SVG' },
];
/** Nome-base do arquivo exportado quando o documento não tem nome. */
export const EXPORT_DEFAULT_BASENAME = 'schema';
/** Prazo para o diagrama devolver a imagem. */
export const EXPORT_IMAGE_TIMEOUT_MS = 30_000;
/** Bloco cercado do Mermaid na documentação em Markdown do núcleo. */
export const MERMAID_FENCE = { OPEN: '```mermaid', CLOSE: '```' } as const;
export const MERMAID_DOC_TITLE = 'schema';

/** De onde vem o SQL a importar. */
export const IMPORT_SOURCE = {
  FILE: 'file',
  CLIPBOARD: 'clipboard',
} as const;
export type ImportSource = (typeof IMPORT_SOURCE)[keyof typeof IMPORT_SOURCE];
export const IMPORT_SQL_FILE_FILTER = { NAME: 'SQL', EXTENSIONS: ['sql'] } as const;

/** O que fazer com o DBML gerado por importar/conectar. */
export const RESULT_TARGET = {
  NEW_DOCUMENT: 'new',
  SAVE_FILE: 'save',
  INSERT_ACTIVE: 'insert',
} as const;
export type ResultTarget = (typeof RESULT_TARGET)[keyof typeof RESULT_TARGET];
export const DBML_FILE_FILTER = { NAME: 'DBML', EXTENSIONS: ['dbml'] } as const;
export const SQLITE_FILE_FILTER = { NAME: 'SQLite', EXTENSIONS: ['db', 'sqlite', 'sqlite3'] } as const;
/** Quebra de linha entre o texto do esquema e o DBML anexado. */
export const APPEND_SEPARATOR = '\n';

/** Escolhas do "guardar conexão". */
export const REMEMBER_CHOICE = { YES: 'yes', NO: 'no' } as const;
export const CONNECT_CHOICE = { SAVED: 'saved', NEW: 'new' } as const;

export const NATIVE_FLOW_TEXT = {
  IMPORT_SOURCE_PLACEHOLDER: 'Importar SQL DDL: de onde vem o SQL?',
  IMPORT_SOURCE_FILE: 'Arquivo .sql',
  IMPORT_SOURCE_FILE_DETAIL: 'Escolher um arquivo no disco',
  IMPORT_SOURCE_CLIPBOARD: 'Área de transferência',
  IMPORT_SOURCE_CLIPBOARD_DETAIL: 'Usar o SQL copiado',
  IMPORT_OPEN_LABEL: 'Importar',
  IMPORT_DIALECT_PLACEHOLDER: 'Em que dialeto o SQL foi escrito?',
  IMPORT_EMPTY: 'Não há SQL para importar.',
  IMPORT_NO_TABLES: 'O SQL não gerou nenhuma tabela.',
  importWarnings: (count: number) => `Importação concluída com ${count} aviso(s). Veja o canal "${OUTPUT_CHANNEL_NAME}".`,
  RESULT_PLACEHOLDER: 'O que fazer com o DBML gerado?',
  RESULT_NEW: 'Abrir como novo esquema',
  RESULT_NEW_DETAIL: 'Documento sem título, ainda não salvo',
  RESULT_SAVE: 'Salvar em um arquivo .dbml',
  RESULT_SAVE_DETAIL: 'Escolher o destino e abrir no diagrama',
  RESULT_INSERT: 'Inserir no esquema ativo',
  RESULT_INSERT_DETAIL: 'Acrescenta ao fim do diagrama aberto',
  SAVE_LABEL: 'Salvar DBML',
  insertConflicts: (names: string) => `Já existem no esquema ativo: ${names}. Nada foi inserido; renomeie ou remova antes.`,
  INSERT_NO_ACTIVE: 'Nenhum diagrama ativo para receber o DBML.',
  INSERT_REJECTED: 'O editor recusou a edição (o arquivo é somente leitura?).',
  CONNECT_DIALECT_PLACEHOLDER: 'Conectar ao banco: qual o banco de dados?',
  CONNECT_SAVED_PLACEHOLDER: 'Há uma conexão guardada para este banco',
  CONNECT_USE_SAVED: 'Usar a conexão guardada',
  CONNECT_USE_SAVED_DETAIL: 'A string de conexão fica no armazenamento seguro do VS Code',
  CONNECT_NEW: 'Informar uma nova conexão',
  connectPrompt: (label: string) => `String de conexão ${label}`,
  connectPlaceholder: (example: string) => `Ex.: ${example}`,
  CONNECT_INVALID: 'String de conexão inválida.',
  CONNECT_SQLITE_OPEN_LABEL: 'Conectar',
  CONNECT_REMEMBER_PLACEHOLDER: 'Guardar esta conexão no armazenamento seguro do VS Code?',
  CONNECT_REMEMBER_YES: 'Guardar',
  CONNECT_REMEMBER_NO: 'Não guardar',
  CONNECT_PROGRESS: 'Lendo o esquema do banco…',
  connectWarnings: (count: number) => `A leitura gerou ${count} aviso(s). Veja o canal "${OUTPUT_CHANNEL_NAME}".`,
  UNTRUSTED: 'A conexão com o banco fica desativada em workspaces não confiáveis.',
  MANAGE_TRUST: 'Gerenciar confiança',
  UNAVAILABLE_PREFIX: 'A conexão com o banco não está disponível aqui: ',
  FAILED_PREFIX: 'Falha na operação: ',
  SHOW_LOG: 'Mostrar log',
  EXPORT_FORMAT_PLACEHOLDER: 'Exportar o esquema como…',
  EXPORT_DIALECT_PLACEHOLDER: 'Dialeto do SQL exportado',
  EXPORT_RECORDS_PLACEHOLDER: 'Este esquema tem dados de exemplo (Records). Incluir no SQL?',
  EXPORT_SAVE_LABEL: 'Exportar',
  EXPORT_NO_ACTIVE: 'Abra um diagrama DBML para exportar.',
  exportDone: (name: string) => `Arquivo exportado: ${name}`,
  MIGRATION_NO_ACTIVE: 'Abra um diagrama DBML para gerar a migração.',
  MIGRATION_OPEN_LABEL: 'Migrar a partir deste',
  MIGRATION_OPEN_TITLE: 'Versão anterior do esquema (a migração leva dela para o diagrama ativo)',
  MIGRATION_DIALECT_PLACEHOLDER: 'Dialeto da migração',
  MIGRATION_RENAME_PLACEHOLDER: 'Marque o que foi renomeado; o resto será removido e criado de novo',
  MIGRATION_EMPTY: 'Nada muda no banco: não há o que migrar.',
  MIGRATION_UP_TITLE: 'Aplicar (up)',
  MIGRATION_DOWN_TITLE: 'Desfazer (down): copie para outro arquivo antes de executar',
  migrationDestructive: (count: number) => `A migração tem ${count} mudança(s) que perdem dados. Revise os avisos no script.`,
  COMPARE_NO_ACTIVE: 'Abra um diagrama DBML para comparar com o banco.',
  COMPARE_IN_SYNC: 'Banco em dia com o modelo.',
  comparePlaceholder: (count: number) => `${count} diferença(s) entre o modelo e o banco`,
  COMPARE_BRING: 'Ver diferenças e trazer para o modelo',
  COMPARE_BRING_DETAIL: 'O diagrama ativo passa a ter o que está no banco',
  COMPARE_MIGRATE: 'Gerar migração SQL',
  COMPARE_MIGRATE_DETAIL: 'O banco passa a ter o que está no modelo',
  COMPARE_ITEMS_PLACEHOLDER: 'Marque o que trazer do banco para o modelo',
  CHANGE_LABEL: { added: 'falta no banco', removed: 'falta no modelo', modified: 'diferente' },
  COMPARE_NOTHING_APPLIED: 'Não foi possível trazer só esta escolha. Inclua a tabela ou a coluna de que ela depende.',
  COMPARE_OLD_CLI: 'A CLI dbml instalada não sabe ler os nomes das constraints. Atualize o app DB Modeling (a CLI vem com ele).',
  IMAGE_NOT_DELIVERED: 'O diagrama não recebeu o pedido de exportação.',
} as const;

/** O que o SQL exportado leva quando o esquema tem `Records`. */
export const SQL_CONTENT = { STRUCTURE: 'structure', WITH_RECORDS: 'withRecords' } as const;
export type SqlContent = (typeof SQL_CONTENT)[keyof typeof SQL_CONTENT];
export const SQL_CONTENT_LABEL: Readonly<Record<SqlContent, string>> = {
  [SQL_CONTENT.STRUCTURE]: 'Só a estrutura',
  [SQL_CONTENT.WITH_RECORDS]: 'Incluir dados de exemplo (INSERT)',
};

/** O que fazer com as diferenças entre o banco e o modelo. */
export const COMPARE_CHOICE = { BRING: 'bring', MIGRATE: 'migrate' } as const;

/** Ícone de cada tipo de diferença nas QuickPicks. */
export const CHANGE_ICON = { added: '$(diff-added)', removed: '$(diff-removed)', modified: '$(diff-modified)' } as const;

/** Aviso do núcleo cujo `target` é a dica `antigo=novo`. */
export const POSSIBLE_RENAME_CODE = 'possible_rename';

/** Opção de `dbml import` que mantém os nomes reais das constraints. */
export const CONSTRAINT_NAMES_FLAG = '--constraint-names';

export const NATIVE_FLOW_MESSAGE = {
  EXPORT_TIMEOUT: 'O diagrama não devolveu a imagem a tempo.',
  EXPORT_EMPTY: 'O diagrama devolveu uma imagem vazia.',
} as const;

/** Arquivo do núcleo Wasm que o esbuild copia para `dist/` (o host o lê via `workspace.fs`). */
export const HOST_WASM_FILE = 'dbml_wasm_bg.wasm';

// --- Sala colaborativa ao vivo (ADR 0013) ------------------------------------------------------

/** Chaves de configuração da sala (seção `dbmodeling`). */
export const COLLAB_SETTING = {
  SECTION: 'dbmodeling',
  DISPLAY_NAME: 'collabDisplayName',
  RELAY_URL: 'collabRelayUrl',
  /** Convidado aceita o upgrade P2P (padrão `true`); `false` fica sempre no relay. */
  P2P_ALLOW_AS_GUEST: 'collab.p2p.allowAsGuest',
  /** Servidores STUN usados pelo `rtc-edge` (`[]` desliga o STUN). */
  P2P_STUN_SERVERS: 'collab.p2p.stunServers',
} as const;

/** Context keys (`when`) da sala ao vivo. */
export const COLLAB_CONTEXT_KEY = {
  ACTIVE: 'dbmodeling.collabActive',
  HOST: 'dbmodeling.collabHost',
  /** A sessão usa o `rtc-edge` (Sala P2P). */
  P2P: 'dbmodeling.collabP2p',
  /** A sessão é Host de uma sala direta (emite convites de uso único). */
  DIRECT_HOST: 'dbmodeling.collabDirectHost',
} as const;

/** `contextValue` dos itens da view Participantes. */
export const COLLAB_TREE_CONTEXT = {
  PEER: 'collabPeer',
  SELF: 'collabSelf',
} as const;

export const COLLAB_TIMING = {
  /** Debounce da gravação do sidecar pelo Host (igual ao flush do Host Rust). */
  SIDECAR_FLUSH_DEBOUNCE_MS: 400,
  /** Throttle do cursor/viewport local (igual ao resto da feature). */
  PRESENCE_THROTTLE_MS: 50,
  /** Tentativas de aplicar o texto remoto quando o editor recusa a edição (versão mudou). */
  MAX_TEXT_FLUSH_ATTEMPTS: 5,
  /** Intervalo mínimo entre avisos de "Somente leitura (Viewer)". */
  READ_ONLY_WARN_INTERVAL_MS: 3_000,
  /** Prazo para o `dbml relay` local anunciar a porta. */
  RELAY_START_TIMEOUT_MS: 10_000,
  /** Prazo do `DELETE` que encerra a sala no relay (o encerramento local não espera mais que isto). */
  CLOSE_ROOM_TIMEOUT_MS: 4_000,
  MS_PER_MINUTE: 60_000,
} as const;

/** Quebras de linha: o Y.Text da sala é sempre LF; o documento pode ser CRLF. */
export const COLLAB_EOL = {
  LF: '\n',
  CRLF: '\r\n',
  CRLF_RE: /\r\n/g,
} as const;

/** Como a extensão sobe o `dbml relay` da rede local. */
export const COLLAB_RELAY_CLI = {
  SUBCOMMAND: 'relay',
  HOST_FLAG: '--host',
  PORT_FLAG: '--port',
  BIND_ALL: '0.0.0.0',
  /** Porta 0: o SO escolhe uma livre; a CLI anuncia a real no stdout. */
  EPHEMERAL_PORT: '0',
  LOOPBACK: '127.0.0.1',
  /** Linha `... listening on http://<addr>:<porta>` impressa pelo `run_relay_server`. */
  LISTEN_RE: /listening on http:\/\/\S+:(\d+)/,
  IPV4_FAMILY: 'IPv4',
  HTTP_SCHEME: 'http://',
  /** Teto da saída acumulada do relay filho: só precisa conter a linha com a porta. */
  MAX_OUTPUT_CHARS: 8 * 1024,
} as const;

/**
 * Sidecar WebRTC `dbml rtc-edge` (ADR 0014, design §10.1). Segredos só por stdin; o stdout traz um
 * evento JSON por linha; o WebSocket local fica em loopback e exige o token efêmero na query.
 */
export const COLLAB_RTC_EDGE = {
  SUBCOMMAND: 'rtc-edge',
  /** Parâmetro de query com o token efêmero (o `WsCollabTransport` só recebe uma URL). */
  TOKEN_QUERY_PARAM: 'edge_token',
  LOOPBACK: '127.0.0.1',
  WS_SCHEME: 'ws://',
  /** Caminho do WebSocket local: o edge aceita qualquer um; imita o do relay por clareza. */
  WS_ROOM_PATH_PREFIX: '/ws/room/',
  MODE: {
    GUEST: 'guest',
    HOST: 'host',
    DIRECT_HOST: 'direct-host',
    DIRECT_GUEST: 'direct-guest',
  },
  EVENT: {
    LISTENING: 'listening',
    TRANSPORT: 'transport',
    RECONCILE: 'reconcile',
    DIRECT_INVITE: 'direct_invite',
    DIRECT_ANSWER: 'direct_answer',
    DIRECT_ACCEPTED: 'direct_accepted',
    DIRECT_CLOSED: 'direct_closed',
    /** Retentativa automática da sala direta (`attempt`/`max`); versões antigas da extensão a ignoram. */
    DIRECT_RECONNECTING: 'direct_reconnecting',
    ERROR: 'error',
  },
  /** Motivo do `direct_closed` quando as retentativas automáticas se esgotaram. */
  REASON_DIRECT_RECONNECT_EXHAUSTED: 'direct_reconnect_exhausted',
  CMD: {
    CREATE_DIRECT_INVITE: 'create_direct_invite',
    ACCEPT_ANSWER: 'accept_answer',
    FORCE_RELAY: 'force_relay',
    SET_P2P_ENABLED: 'set_p2p_enabled',
  },
  /** Código estável de `error` quando o edge recusou a configuração. */
  ERROR_BAD_CONFIG: 'bad_config',
  /** Códigos estáveis de `error` da sala direta. */
  ERROR_INVALID_INVITE: 'invalid_invite',
  ERROR_INVITE_EXPIRED: 'invite_expired',
  /** Códigos de `error` que respondem a um comando em andamento (o resto é evento sem pedido). */
  COMMAND_REPLY_ERRORS: ['direct_failed', 'bad_command', 'p2p_unavailable'],
  /** Trechos (minúsculos) das mensagens do edge para distinguir convite já usado / expirado. */
  MESSAGE_INVITE_USED: 'já usado',
  MESSAGE_INVITE_EXPIRED: 'expirad',
  /** Teto da saída acumulada do edge antes do `listening` (só precisa caber uma linha). */
  MAX_OUTPUT_CHARS: 16 * 1024,
  /** Teto de uma linha do stdout (o evento `direct_invite` carrega um link com o offer). */
  MAX_LINE_CHARS: 64 * 1024,
  /** Prazo para o edge anunciar a porta (o STUN do convidado direto roda depois do `listening`). */
  START_TIMEOUT_MS: 15_000,
  /** Prazo para a resposta a um comando (`direct_invite` / `direct_accepted`). */
  COMMAND_TIMEOUT_MS: 15_000,
  /** Prazo do `direct_answer` do convidado direto (verificação do convite + coleta de candidatos). */
  ANSWER_TIMEOUT_MS: 20_000,
  /** Folga somada a `RTC_SHUTDOWN_GRACE_MS` antes de matar um edge que não saiu com o EOF. */
  KILL_SLACK_MS: 500,
} as const;

export const COLLAB_HTTP = {
  METHOD_POST: 'POST',
  METHOD_DELETE: 'DELETE',
  CONTENT_TYPE: 'Content-Type',
  AUTHORIZATION: 'Authorization',
  BEARER_PREFIX: 'Bearer ',
  JSON: 'application/json',
  STATUS_CREATED: 201,
  STATUS_NO_CONTENT: 204,
  /** Sala já inexistente no relay: o objetivo do `DELETE` está cumprido. */
  STATUS_NOT_FOUND: 404,
} as const;

/** Rótulos de papel exibidos na UI (pt-BR). */
export const COLLAB_ROLE_LABEL: Record<string, string> = {
  host: 'Host',
  editor: 'Editor',
  viewer: 'Viewer',
};

/** Ícone da cor do participante na árvore (SVG em data URI). */
export const COLLAB_PEER_ICON = {
  svg: (color: string) =>
    `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><circle cx="8" cy="8" r="5" fill="${color}"/></svg>`,
  DATA_URI_PREFIX: 'data:image/svg+xml;utf8,',
  /** Participante ligado por link direto (P2P): o círculo ganha uma corrente branca. */
  svgDirect: (color: string) =>
    `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><circle cx="8" cy="8" r="7.5" fill="${color}"/>` +
    `<g fill="none" stroke="#ffffff" stroke-width="1.4"><rect x="3" y="6.2" width="6" height="3.6" rx="1.8"/><rect x="7" y="6.2" width="6" height="3.6" rx="1.8"/></g></svg>`,
  /** Ícone (codicon) da ação Seguir. */
  FOLLOW: 'eye',
} as const;

/** Textos da sala ao vivo (pt-BR). */
export const COLLAB_TEXT = {
  STATUS_IDLE: '$(broadcast) Ao vivo',
  STATUS_IDLE_TOOLTIP: 'Sala ao vivo: hospedar ou entrar com link',
  status: (role: string, count: number) => `$(broadcast) ${role} · ${count}`,
  statusTooltip: (role: string, count: number) => `Sala ao vivo (${role}) com ${count} participante(s). Clique para ações`,
  STATUS_RECONNECTING: '$(sync~spin) Reconectando à sala…',
  ASK_NAME_PROMPT: 'Seu nome na sala ao vivo (visto pelos outros participantes)',
  ASK_NAME_PLACEHOLDER: 'Ex.: Ana',
  ASK_RELAY_PROMPT: 'URL do relay E2EE (ex.: wss://relay.exemplo.com)',
  ASK_LINK_PROMPT: 'Cole o link de convite (Editor ou Viewer)',
  ASK_LINK_PLACEHOLDER: 'http://host:porta/#room=...&t=...&k=...',
  INVALID_LINK: 'Link de convite inválido: esperado http(s)://host/#room=...&t=...&k=... (o link precisa trazer a chave k).',
  NO_DIAGRAM: 'Abra um diagrama .dbml no DB Modeling antes de usar a sala ao vivo.',
  ALREADY_IN_ROOM: 'Este diagrama já está numa sala ao vivo. Saia antes de hospedar ou entrar em outra.',
  NOT_IN_ROOM: 'Este diagrama não está numa sala ao vivo.',
  NOT_HOST: 'Só o Host tem os links de convite.',
  NO_PEERS: 'Ninguém para seguir ainda.',
  FOLLOW_PLACEHOLDER: 'Seguir a câmera de quem?',
  ACTIONS_PLACEHOLDER: 'Sala ao vivo',
  READ_ONLY: 'Somente leitura (Viewer): suas edições foram desfeitas.',
  HOST_DISCONNECTED: 'Host desconectado: a sala continua, mas nada é gravado em disco até ele voltar.',
  HOST_RECONNECTED: 'Host reconectado.',
  ROOM_CLOSED: 'A sala ao vivo foi encerrada pelo Host.',
  UNAUTHORIZED: 'Acesso negado à sala ao vivo (link inválido ou expirado).',
  ROOM_FULL: 'A sala ao vivo está cheia: tente entrar de novo mais tarde.',
  CONNECTION_LOST: 'Conexão com a sala ao vivo perdida (várias tentativas de reconexão falharam).',
  CLOSED_OTHER: 'A conexão com a sala ao vivo foi encerrada.',
  CLOSE_ROOM_FAILED: 'Não foi possível avisar o relay do encerramento; os participantes só saberão quando a conexão cair.',
  RELAY_LAN_EXITED: 'O relay da rede local terminou; a sala ao vivo foi encerrada.',
  HOST_EDITOR_CLOSED: 'Você fechou o diagrama de uma sala ao vivo que hospeda; ela continua ativa até você encerrá-la.',
  LEFT: 'Você saiu da sala ao vivo.',
  HOSTING: 'Sala ao vivo iniciada. Copie o link de Editor ou de Viewer para convidar.',
  JOINED: (role: string) => `Você entrou na sala ao vivo como ${role}.`,
  EDITOR_LINK_COPIED: 'Link de Editor copiado.',
  VIEWER_LINK_COPIED: 'Link de Viewer copiado.',
  relayFailed: (detail: string) => `Não foi possível criar a sala no relay: ${detail}`,
  lanFailed: (detail: string) => `Não foi possível subir o relay da rede local: ${detail}`,
  LAN_UNAVAILABLE: 'Hospedar na rede local precisa da CLI dbml e não está disponível no VS Code para a Web.',
  RELAY_EXITED: 'O relay local terminou antes de anunciar a porta.',
  RELAY_TIMEOUT: 'O relay local não respondeu a tempo.',
  YOU: '(você)',
  /** Papel ainda não confirmado pelo `Welcome`. */
  ROLE_PENDING: 'conectando…',
  FOLLOWING: 'seguindo',
  ACTION_HOST_RELAY: '$(cloud-upload) Hospedar via relay',
  ACTION_HOST_LAN: '$(broadcast) Hospedar na rede local',
  ACTION_JOIN: '$(link) Entrar com link',
  ACTION_COPY_EDITOR: '$(copy) Copiar link de Editor',
  ACTION_COPY_VIEWER: '$(eye) Copiar link de Viewer',
  ACTION_FOLLOW: '$(eye) Seguir participante',
  ACTION_LEAVE: '$(debug-disconnect) Sair da sala',
  ACTION_STOP: '$(debug-stop) Encerrar sala',
  /** Botão do aviso (sem codicon). */
  BUTTON_STOP: 'Encerrar sala',
  BUTTON_FORCE_RELAY: 'Forçar via relay',
  /** Dica quando a sala é P2P mas a CLI `dbml` não pôde rodar: a sala segue pelo WebSocket. */
  P2P_CLI_HINT:
    'Conexão direta (P2P) indisponível: a sala segue pelo relay (WebSocket). Para ligar o P2P, instale a CLI dbml (https://github.com/dbmodeling/dbml/releases) ou aponte "dbmodeling.cliPath" para ela.',
  DIRECT_ANSWER_COPIED: 'Código de resposta copiado: envie-o ao Host para completar a conexão direta.',
  HOSTING_DIRECT: 'Sala direta iniciada. Peça um convite de uso único para cada convidado.',
  P2P_UNAVAILABLE: 'Sala P2P precisa da CLI dbml e não está disponível no VS Code para a Web.',
  edgeFailed: (detail: string) => `Não foi possível iniciar a conexão direta (rtc-edge): ${detail}`,
  EDGE_EXITED: 'O processo de conexão direta (rtc-edge) terminou; a sala ao vivo foi encerrada.',
  EDGE_START_TIMEOUT: 'O rtc-edge não respondeu a tempo.',
  EDGE_START_EXITED: 'O rtc-edge terminou antes de anunciar a porta.',
  EDGE_COMMAND_TIMEOUT: 'O rtc-edge não respondeu ao comando a tempo.',
  EDGE_NOT_DIRECT_HOST: 'Esta sala não hospeda convites diretos.',
  /** Item do seletor "Hospedar sala" (QuickPick) e aviso não-modal de exposição do IP. */
  ACTION_HOST_P2P_RELAY: '$(globe) Sala P2P (com relay de sinalização)',
  ACTION_HOST_P2P_DIRECT: '$(plug) Sala P2P direta (sem servidor)',
  P2P_IP_WARNING: 'Conexão direta: os participantes veem seu IP.',
  P2P_RELAY_DETAIL: 'O relay só sinaliza; os dados vão direto entre os participantes quando a rede permitir.',
  P2P_DIRECT_DETAIL: 'Sem servidor: cada convidado recebe um convite de uso único e devolve um código de resposta.',
  HOST_P2P_PLACEHOLDER: 'Hospedar sala P2P',
  ACTION_TOGGLE_P2P: '$(link) Alternar conexão direta (P2P)',
  ACTION_FORCE_RELAY: '$(cloud) Forçar via relay',
  ACTION_INVITE_DIRECT: '$(mail) Convidar sem servidor',
  ACTION_ACCEPT_ANSWER: '$(check) Aceitar resposta de convidado',
  /** Estado do caminho de dados (status bar, view Participantes e tooltip). */
  TRANSPORT_DIRECT: 'Direto (P2P)',
  TRANSPORT_CONNECTING: 'Conectando direto…',
  TRANSPORT_RELAY: 'Via relay',
  statusWithTransport: (base: string, transport: string) => `${base} · ${transport}`,
  PEER_DIRECT: 'conexão direta',
  P2P_NOT_IN_ROOM: 'Esta sala não usa conexão direta (P2P).',
  P2P_DIRECT_NO_RELAY: 'Sala direta não tem relay: a conexão é só P2P.',
  P2P_ENABLED: 'Conexão direta (P2P) ligada.',
  P2P_DISABLED: 'Conexão direta (P2P) desligada: a sala segue via relay.',
  ASK_INVITE_ROLE_PLACEHOLDER: 'Papel do convidado',
  INVITE_ROLE_EDITOR: 'Editor',
  INVITE_ROLE_VIEWER: 'Viewer',
  directInviteCopied: (role: string, minutes: number) =>
    `Convite de ${role} copiado (uso único, expira em ${minutes} min). Envie-o ao convidado; ele devolve um código de resposta.`,
  ASK_ANSWER_PROMPT: 'Cole o código de resposta do convidado',
  ASK_ANSWER_PLACEHOLDER: 'dbml-answer:...',
  DIRECT_ANSWER_ACCEPTED: 'Convidado conectado.',
  INVITE_USED: 'Convite já usado',
  INVITE_EXPIRED: 'Convite expirado — gere um novo',
  INVITE_INVALID: 'Convite inválido ou adulterado',
  DIRECT_LOST: 'Conexão perdida — peça um novo convite',
  DIRECT_RECONNECT_EXHAUSTED: 'Não foi possível conectar. Gere um convite novo.',
  directRetrying: (attempt: number, max: number) => `Tentando de novo (${attempt}/${max})…`,
  directFailed: (detail: string) => `Não foi possível concluir a conexão direta: ${detail}`,
  INVALID_DIRECT_LINK: 'Convite direto inválido: esperado um link com #o= (offer) e #os= (assinatura) além da chave e de #h=.',
} as const;

/** "Reportar problema": formulário de nova issue e ids dos campos que o link preenche (nunca dados do schema). */
export const REPORT_ISSUE = {
  BASE_URL: 'https://github.com/dbmodeling/dbml/issues/new?template=relatar-problema.yml',
  KEY: { VERSION: 'versao', SYSTEM: 'sistema', MODALITY: 'modalidade' },
  MODALITY: 'VS Code',
  VSCODE_LABEL: 'VS Code',
  WEB_HOST: 'web',
} as const;
