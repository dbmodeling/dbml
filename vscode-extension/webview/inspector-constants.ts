/**
 * Constantes do painel Properties (inspector fase 1 e reutilizado na fase 2).
 * Zero strings ou números mágicos; nenhuma cor literal (paleta vem de `table_colors()`).
 */

export const INSPECTOR_METRICS = {
  DEFAULT_WIDTH: 280,
  MIN_WIDTH: 200,
  MAX_WIDTH: 480,
  COLLAPSED_WIDTH: 28,
  RESIZE_HANDLE_W: 4,
  BORDER_W: 1,
  RADIUS: 2,
  SWATCH_SIZE: 18,
  ICON_SIZE: 16,
  COUNT_RADIUS: 8,
  COUNT_PAD_X: 6,
  PAD: 12,
  GAP: 10,
  GAP_SM: 6,
  GAP_XS: 4,
  INPUT_PAD_Y: 4,
  INPUT_PAD_X: 6,
  BUTTON_PAD_Y: 5,
  BUTTON_PAD_X: 10,
  FONT_SM: 11,
  TEXTAREA_ROWS: 3,
  Z_INDEX: 3,
} as const;

export const INSPECTOR_CLS = {
  PANEL: 'dbm-inspector-panel',
  PANEL_COLLAPSED: 'is-collapsed',
  RESIZER: 'dbm-inspector-resizer',
  HEADER: 'dbm-inspector-header',
  HEADER_TITLE: 'dbm-inspector-title',
  TOGGLE: 'dbm-inspector-toggle',
  BODY: 'dbm-inspector-body',
  EMPTY: 'dbm-inspector-empty',
  EMPTY_TEXT: 'dbm-inspector-empty-text',
  EMPTY_ACTIONS: 'dbm-inspector-empty-actions',
  SECTION: 'dbm-inspector-section',
  SECTION_HEADER: 'dbm-inspector-section-header',
  SECTION_TITLE: 'dbm-inspector-section-title',
  FIELD: 'dbm-inspector-field',
  LABEL: 'dbm-inspector-label',
  DESC: 'dbm-inspector-desc',
  INPUT: 'dbm-inspector-input',
  SELECT: 'dbm-inspector-select',
  TEXTAREA: 'dbm-inspector-textarea',
  SWATCHES: 'dbm-inspector-swatches',
  SWATCH: 'dbm-inspector-swatch',
  SWATCH_ACTIVE: 'is-active',
  SWATCH_RESET: 'dbm-inspector-swatch-reset',
  BUTTON_PRIMARY: 'dbm-inspector-btn-primary',
  BUTTON_SECONDARY: 'dbm-inspector-btn-secondary',
  BUTTON_LINK: 'dbm-inspector-btn-link',
  BUTTON_ICON: 'dbm-inspector-btn-icon',
  LIST: 'dbm-inspector-list',
  LIST_ITEM: 'dbm-inspector-list-item',
  LIST_ITEM_ACTIVE: 'is-active',
  FLAGS: 'dbm-inspector-flags',
  FLAG: 'dbm-inspector-flag',
  SUBFORM: 'dbm-inspector-subform',
  INLINE_ROW: 'dbm-inspector-inline-row',
  SUMMARY: 'dbm-inspector-summary',
  ENTITY_HEADER: 'dbm-inspector-entity-header',
  ENTITY_ICON: 'dbm-inspector-entity-icon',
  ENTITY_NAME: 'dbm-inspector-entity-name',
  ENTITY_KIND: 'dbm-inspector-entity-kind',
  COUNT: 'dbm-inspector-count',
  COLUMN_ROW: 'dbm-inspector-column-row',
  COLUMN_SELECT: 'dbm-inspector-column-select',
  COLUMN_NAME: 'dbm-inspector-column-name',
  COLUMN_TYPE: 'dbm-inspector-column-type',
  COLUMN_PK: 'dbm-inspector-column-pk',
  CODICON: 'codicon',
  ICON_TABLE: 'codicon-table',
  ICON_KEY: 'codicon-key',
} as const;

export const INSPECTOR_ATTR = {
  ROLE: 'role',
  ARIA_LABEL: 'aria-label',
  ARIA_EXPANDED: 'aria-expanded',
  ARIA_PRESSED: 'aria-pressed',
  FOR: 'for',
  ID: 'id',
  TYPE: 'type',
  VALUE: 'value',
  PLACEHOLDER: 'placeholder',
  ROWS: 'rows',
  DATA_FIELD: 'data-field',
  DATA_ITEM: 'data-item',
  DATA_ACTION: 'data-action',
  DATA_COLOR: 'data-color',
} as const;

export const INSPECTOR_ROLE = {
  COMPLEMENTARY: 'complementary',
  REGION: 'region',
  SEPARATOR: 'separator',
  LIST: 'list',
  LISTITEM: 'listitem',
} as const;

export const INSPECTOR_TAG = {
  ASIDE: 'aside',
  DIV: 'div',
  HEADER: 'header',
  SECTION: 'section',
  H2: 'h2',
  H3: 'h3',
  P: 'p',
  LABEL: 'label',
  INPUT: 'input',
  SELECT: 'select',
  OPTION: 'option',
  TEXTAREA: 'textarea',
  BUTTON: 'button',
  SPAN: 'span',
  STYLE: 'style',
} as const;

export const INPUT_TYPE = {
  TEXT: 'text',
  CHECKBOX: 'checkbox',
  BUTTON: 'button',
} as const;

export const INSPECTOR_EVENT = {
  CLICK: 'click',
  CHANGE: 'change',
  KEY_DOWN: 'keydown',
  POINTER_DOWN: 'pointerdown',
  POINTER_MOVE: 'pointermove',
  POINTER_UP: 'pointerup',
} as const;

export const COLUMN_FLAG = {
  PK: 'pk',
  FK: 'fk',
  NOT_NULL: 'not null',
  UNIQUE: 'unique',
} as const;

export const COLUMN_FLAGS: ReadonlyArray<{ id: string; label: string; ariaLabel: string }> = [
  { id: COLUMN_FLAG.PK, label: 'PK', ariaLabel: 'Chave primária (PK)' },
  { id: COLUMN_FLAG.FK, label: 'FK', ariaLabel: 'Chave estrangeira (FK)' },
  { id: COLUMN_FLAG.NOT_NULL, label: 'NN', ariaLabel: 'Não nulo (Not Null)' },
  { id: COLUMN_FLAG.UNIQUE, label: 'UQ', ariaLabel: 'Único (Unique)' },
];

export const REF_KINDS: ReadonlyArray<{ value: string; label: string }> = [
  { value: 'ManyToOne', label: 'N : 1 (>)' },
  { value: 'OneToMany', label: '1 : N (<)' },
  { value: 'OneToOne', label: '1 : 1 (-)' },
  { value: 'ManyToMany', label: 'N : N (<>)' },
];

export const REF_ACTIONS: ReadonlyArray<{ value: string; label: string }> = [
  { value: '', label: '(Padrão)' },
  { value: 'no_action', label: 'no action' },
  { value: 'restrict', label: 'restrict' },
  { value: 'cascade', label: 'cascade' },
  { value: 'set_null', label: 'set null' },
  { value: 'set_default', label: 'set default' },
];

export const INDEX_TYPES: ReadonlyArray<{ value: string; label: string }> = [
  { value: '', label: '(Padrão)' },
  { value: 'btree', label: 'btree' },
  { value: 'hash', label: 'hash' },
  { value: 'gin', label: 'gin' },
  { value: 'gist', label: 'gist' },
];

export const INSPECTOR_TEXT = {
  PANEL_TITLE: 'Propriedades',
  TOGGLE_COLLAPSE: 'Recolher painel de propriedades',
  TOGGLE_EXPAND: 'Expandir painel de propriedades',
  RESIZE_LABEL: 'Redimensionar painel de propriedades',
  COLLAPSE_GLYPH: '›',
  EXPAND_GLYPH: '‹',
  EMPTY_HELP: 'Selecione uma tabela, enum ou relação no diagrama para editar suas propriedades.',
  EMPTY_NEW_TABLE: 'Nova tabela',
  EMPTY_IMPORT_SQL: 'Importar SQL DDL',
  TABLE_NAME_LABEL: 'Nome',
  TABLE_GROUP_LABEL: 'Grupo',
  TABLE_KIND: 'tabela',
  TABLE_GROUP_DESC: 'TableGroup ao qual a tabela pertence.',
  TABLE_GROUP_NONE: '(Sem grupo)',
  TABLE_COLOR_LABEL: 'Cor do cabeçalho',
  TABLE_COLOR_DEFAULT: 'Padrão',
  TABLE_NOTE_LABEL: 'Nota',
  TABLE_NOTE_PLACEHOLDER: 'Descrição da tabela…',
  COLUMNS_SECTION: 'Colunas',
  ADD_COLUMN: 'Adicionar coluna',
  COLUMN_PK_LABEL: 'Chave primária',
  DELETE_COLUMN: 'Remover coluna',
  COLUMN_SECTION: 'Coluna selecionada',
  COLUMN_NAME_LABEL: 'Nome da coluna',
  COLUMN_TYPE_LABEL: 'Tipo',
  COLUMN_TYPE_DESC: 'Tipo SQL ou enum.',
  COLUMN_FLAGS_LABEL: 'Restrições',
  COLUMN_DEFAULT_LABEL: 'Valor padrão',
  COLUMN_DEFAULT_PLACEHOLDER: "Ex.: 'active' ou `now()`",
  COLUMN_CHECK_LABEL: 'Check',
  COLUMN_CHECK_PLACEHOLDER: 'Ex.: amount > 0',
  COLUMN_NOTE_LABEL: 'Nota da coluna',
  COLUMN_NOTE_PLACEHOLDER: 'Descrição da coluna…',
  INDEXES_SECTION: 'Índices',
  ADD_INDEX: '+ Índice',
  DELETE_INDEX: 'Remover índice',
  INDEX_COLUMNS_LABEL: 'Colunas / expressões',
  INDEX_COLUMNS_DESC: 'Separadas por vírgula; use crases para expressões.',
  INDEX_NAME_LABEL: 'Nome do índice',
  INDEX_TYPE_LABEL: 'Tipo de índice',
  INDEX_UNIQUE_LABEL: 'Unique',
  INDEX_PK_LABEL: 'PK',
  ENUM_SECTION: 'Enum',
  ENUM_NAME_LABEL: 'Nome do enum',
  ENUM_VALUES_SECTION: 'Valores',
  ADD_ENUM_VALUE: '+ Valor',
  MOVE_UP: 'Mover para cima',
  MOVE_DOWN: 'Mover para baixo',
  DELETE_ENUM_VALUE: 'Remover valor',
  UP_GLYPH: '↑',
  DOWN_GLYPH: '↓',
  REMOVE_GLYPH: '×',
  REF_SECTION: 'Relação',
  REF_KIND_LABEL: 'Cardinalidade',
  REF_ON_DELETE_LABEL: 'On delete',
  REF_ON_UPDATE_LABEL: 'On update',
  LINK_TABLE_LABEL: 'Nova relação (FK)',
  LINK_TABLE_DESC: 'Cria uma referência para outra tabela.',
  LINK_TABLE_PLACEHOLDER: 'Selecionar tabela destino…',
  DELETE_TABLE: 'Excluir tabela',
  DELETE_ENUM: 'Excluir enum',
  DELETE_REF: 'Excluir relação',
} as const;

/** Forma de um dicionário de textos do Properties; `INSPECTOR_TEXT` (pt-BR) é a referência das chaves. */
export type InspectorText = { readonly [K in keyof typeof INSPECTOR_TEXT]: string };

export const INSPECTOR_STATE_KEY = {
  WIDTH: 'inspectorWidth',
  COLLAPSED: 'inspectorCollapsed',
} as const;
