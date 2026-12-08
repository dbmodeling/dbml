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
];

export const TEXT_CHANGE_DEBOUNCE_MS = 80;
export const MAX_SESSION_SELECTION = 500;

/** Constantes do host ACP (Agent Client Protocol) na extensão VS Code. */
export const ACP_CLIENT_NAME = 'db-modeling-vscode';
export const ACP_LAYOUT_SIDECAR_SUFFIX = '.layout.json';
export const ACP_MAX_FS_BYTES = 4 * 1024 * 1024;
export const ACP_REGISTRY_URL = 'https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json';
export const ACP_REGISTRY_FALLBACK_URL =
  'https://github.com/agentclientprotocol/registry/releases/latest/download/registry.json';
/** Versão anunciada em `clientInfo` no `initialize` do ACP. */
export const ACP_CLIENT_VERSION = '0.5.0';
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
} as const;

/** Comandos das views nativas. */
export const TREE_COMMAND = {
  NEW_TABLE: 'dbmodeling.newTable',
  FILTER_SCHEMA: 'dbmodeling.filterSchema',
  /** Esquece a conexão salva do banco do item (ação inline da view Connections). */
  FORGET_CONNECTION: 'dbmodeling.forgetConnection',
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
  ZOOM_OUT: 'dbmodeling.zoomOut',
  ZOOM_IN: 'dbmodeling.zoomIn',
  ZOOM_FIT: 'dbmodeling.zoomFit',
  ZOOM_TO_SELECTION: 'dbmodeling.zoomToSelection',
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

/** Nós das árvores Schema e Relationships. */
export const TREE_NODE_KIND = {
  GROUP: 'group',
  TABLE: 'table',
  ENUMS_FOLDER: 'enums',
  ENUM: 'enum',
  REF: 'ref',
  PROBLEM: 'problem',
  CONNECTION: 'connection',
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
  EXPORT: 'dbmodeling.export',
  EXPORT_IMAGE: 'dbmodeling.exportImage',
  EXPORT_DBML: 'dbmodeling.exportDbml',
  EXPORT_CODE: 'dbmodeling.exportCode',
} as const;

/** Todos os comandos `dbmodeling.*` contribuídos em `package.json` (fonte única para teste de consistência). */
export const MANIFEST_COMMAND_IDS: readonly string[] = [
  COMMAND_ID.OPEN_WORKBENCH,
  COMMAND_ID.NEW_FILE,
  COMMAND_ID.OPEN_CANVAS,
  COMMAND_ID.OPEN_TEXT_BESIDE,
  COMMAND_ID.SET_ZOOM,
  COMMAND_ID.GO_TO_TABLE,
  COMMAND_ID.SHOW_SHORTCUTS,
  COMMAND_ID.OPEN_PROPERTIES,
  TREE_COMMAND.FILTER_SCHEMA,
  TREE_COMMAND.FORGET_CONNECTION,
  DIAGRAM_ACTION_COMMAND.SELECT_TOOL,
  DIAGRAM_ACTION_COMMAND.HAND_TOOL,
  DIAGRAM_ACTION_COMMAND.NEW_TABLE,
  DIAGRAM_ACTION_COMMAND.NEW_ENUM,
  DIAGRAM_ACTION_COMMAND.GROUP_SELECTION,
  DIAGRAM_ACTION_COMMAND.DELETE_SELECTION,
  DIAGRAM_ACTION_COMMAND.RELAYOUT,
  DIAGRAM_ACTION_COMMAND.FOCUS_MODE,
  DIAGRAM_ACTION_COMMAND.ZOOM_OUT,
  DIAGRAM_ACTION_COMMAND.ZOOM_IN,
  DIAGRAM_ACTION_COMMAND.ZOOM_FIT,
  DIAGRAM_ACTION_COMMAND.ZOOM_TO_SELECTION,
  NATIVE_FLOW_COMMAND.IMPORT_SQL,
  NATIVE_FLOW_COMMAND.CONNECT_DATABASE,
  NATIVE_FLOW_COMMAND.EXPORT,
  NATIVE_FLOW_COMMAND.EXPORT_IMAGE,
  NATIVE_FLOW_COMMAND.EXPORT_DBML,
  NATIVE_FLOW_COMMAND.EXPORT_CODE,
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
export const OPEN_BOTH_URI_SCHEMES: readonly string[] = ['file', 'untitled', 'vscode-vfs'];
/** Meio do nome do arquivo temporário usado na gravação atômica. */
export const TEMP_FILE_INFIX = '.tmp-';

/** Comandos internos do VS Code e ids que os fluxos usam. */
export const NATIVE_FLOW_BUILTIN = {
  MANAGE_TRUST: 'workbench.trust.manage',
  /** Linguagem do documento novo criado pelos fluxos. */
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
/** Chave do `SecretStorage` da última string de conexão lembrada, por banco. */
export const CONNECTION_SECRET_KEY_PREFIX = 'dbmodeling.connection.';
/** Texto que substitui segredos em mensagens de erro e no canal de saída. */
export const REDACTED = '***';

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
  EXPORT_SAVE_LABEL: 'Exportar',
  EXPORT_NO_ACTIVE: 'Abra um diagrama DBML para exportar.',
  exportDone: (name: string) => `Arquivo exportado: ${name}`,
  IMAGE_NOT_DELIVERED: 'O diagrama não recebeu o pedido de exportação.',
} as const;

export const NATIVE_FLOW_MESSAGE = {
  EXPORT_TIMEOUT: 'O diagrama não devolveu a imagem a tempo.',
  EXPORT_EMPTY: 'O diagrama devolveu uma imagem vazia.',
} as const;

/** Arquivo do núcleo Wasm que o esbuild copia para `dist/` (o host o lê via `workspace.fs`). */
export const HOST_WASM_FILE = 'dbml_wasm_bg.wasm';
