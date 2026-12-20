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
  /** Máximo de sugestões no combobox de Tipo. */
  TYPE_OPTIONS_MAX: 40,
  /** Altura máxima da lista de sugestões (px) antes de rolar. */
  LISTBOX_MAX_H: 208,
  LISTBOX_Z_INDEX: 5,
  LISTBOX_OFFSET: 2,
  OPTION_PAD_Y: 3,
  CHIP_PAD_Y: 1,
  CHIP_PAD_X: 6,
  CHIP_RADIUS: 10,
  DISABLED_OPACITY: 0.4,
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
  ICON_LINK: 'codicon-link',
  ICON_ARROW_OUT: 'codicon-arrow-up',
  ICON_ARROW_IN: 'codicon-arrow-down',
  COMBOBOX: 'dbm-inspector-combobox',
  LISTBOX: 'dbm-inspector-listbox',
  OPTION: 'dbm-inspector-option',
  OPTION_ACTIVE: 'is-active',
  OPTION_VALUE: 'dbm-inspector-option-value',
  OPTION_DESC: 'dbm-inspector-option-desc',
  OPTION_EMPTY: 'dbm-inspector-option-empty',
  CHIPS: 'dbm-inspector-chips',
  CHIP: 'dbm-inspector-chip',
  CHIP_ON: 'is-on',
  ERROR: 'dbm-inspector-error',
  HINT: 'dbm-inspector-hint',
  INVALID: 'is-invalid',
  COLUMN_MARKS: 'dbm-inspector-column-marks',
  RELATION_ROW: 'dbm-inspector-relation-row',
  RELATION_TEXT: 'dbm-inspector-relation-text',
  RELATION_KIND: 'dbm-inspector-relation-kind',
  MULTI_ROW: 'dbm-inspector-multi-row',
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
  DATA_VALUE: 'data-value',
  ARIA_CONTROLS: 'aria-controls',
  ARIA_ACTIVEDESCENDANT: 'aria-activedescendant',
  ARIA_AUTOCOMPLETE: 'aria-autocomplete',
  ARIA_SELECTED: 'aria-selected',
  ARIA_INVALID: 'aria-invalid',
  ARIA_DESCRIBEDBY: 'aria-describedby',
  AUTOCOMPLETE: 'autocomplete',
  HIDDEN: 'hidden',
  READONLY: 'readonly',
  DISABLED: 'disabled',
} as const;

/** Valores de `data-action` dos botões do inspector (seletores dos testes e da delegação). */
export const INSPECTOR_ACTION = {
  NEW_TABLE: 'new-table',
  IMPORT_SQL: 'import-sql',
  DELETE_TABLE: 'delete-table',
  SELECT_COLUMN: 'select-column',
  DELETE_COLUMN: 'delete-column',
  ADD_COLUMN: 'add-column',
  ADD_PRESET: 'add-preset',
  DELETE_FROM_PARTIAL: 'delete-from-partial',
  HIDE_INHERITED: 'hide-inherited',
  ADD_RECORD: 'add-record',
  DELETE_RECORD: 'delete-record',
  ADD_INDEX: 'add-index',
  DELETE_INDEX: 'delete-index',
  INDEX_TOGGLE_COLUMN: 'index-toggle-column',
  ADD_ENUM_VALUE: 'add-enum-value',
  REORDER_ENUM_UP: 'reorder-enum-up',
  REORDER_ENUM_DOWN: 'reorder-enum-down',
  DELETE_ENUM_VALUE: 'delete-enum-value',
  DELETE_ENUM: 'delete-enum',
  DELETE_REF: 'delete-ref',
  DELETE_RELATION: 'delete-relation',
  JUNCTION_START: 'junction-start',
  JUNCTION_CONFIRM: 'junction-confirm',
  JUNCTION_CANCEL: 'junction-cancel',
  TOGGLE_INSPECTOR: 'toggle-inspector',
} as const;

/** Valores de `data-field` (e `fieldKey`) dos campos do inspector. */
export const INSPECTOR_FIELD = {
  TABLE_NAME: 'table-name',
  TABLE_GROUP: 'table-group',
  TABLE_NOTE: 'table-note',
  TABLE_COLOR: 'table-color',
  TABLE_COLOR_RESET: 'table-color-reset',
  TABLE_ADD_REF: 'table-add-ref',
  COLUMN_NAME: 'column-name',
  COLUMN_TYPE: 'column-type',
  COLUMN_REFERENCES: 'column-references',
  COLUMN_DEFAULT: 'column-default',
  COLUMN_CHECK: 'column-check',
  COLUMN_NOTE: 'column-note',
  COLUMN_ORIGIN: 'column-origin',
  ENUM_NAME: 'enum-name',
  REF_KIND: 'ref-kind',
  REF_ON_DELETE: 'ref-on-delete',
  REF_ON_UPDATE: 'ref-on-update',
  JUNCTION_NAME: 'junction-name',
} as const;

/** Chaves com sufixo variável (id da flag, índice da linha ou tipo do alvo). */
export const INSPECTOR_KEY_OF = {
  columnFlag: (flagId: string): string => `column-flag-${flagId}`,
  indexColumns: (i: number): string => `index-columns-${i}`,
  indexName: (i: number): string => `index-name-${i}`,
  indexType: (i: number): string => `index-type-${i}`,
  indexUnique: (i: number): string => `index-unique-${i}`,
  indexPk: (i: number): string => `index-pk-${i}`,
  enumValue: (i: number): string => `enum-value-${i}`,
  record: (row: number, col: number): string => `record-${row}-${col}`,
  propertyKey: (targetKind: string): string => `property-key-${targetKind}`,
  propertyValue: (targetKind: string): string => `property-value-${targetKind}`,
  addProperty: (targetKind: string): string => `add-property-${targetKind}`,
  deleteProperty: (targetKind: string): string => `delete-property-${targetKind}`,
} as const;

/** Ações de reordenação de coluna no inspector (`data-action` e delta de `move_column`). */
export const COLUMN_MOVE = {
  ACT_UP: 'move-column-up',
  ACT_DOWN: 'move-column-down',
  DELTA_UP: -1,
  DELTA_DOWN: 1,
} as const;

export const INSPECTOR_ROLE = {
  COMPLEMENTARY: 'complementary',
  REGION: 'region',
  SEPARATOR: 'separator',
  LIST: 'list',
  LISTITEM: 'listitem',
  COMBOBOX: 'combobox',
  LISTBOX: 'listbox',
  OPTION: 'option',
  ALERT: 'alert',
  GROUP: 'group',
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
  INPUT: 'input',
  FOCUS: 'focus',
  BLUR: 'blur',
  MOUSE_DOWN: 'mousedown',
} as const;

/** Teclas tratadas pelos campos do Properties (`KeyboardEvent.key`). */
export const INSPECTOR_KEY = {
  ARROW_DOWN: 'ArrowDown',
  ARROW_UP: 'ArrowUp',
  ENTER: 'Enter',
  ESCAPE: 'Escape',
  HOME: 'Home',
  END: 'End',
} as const;

/** Valores de atributos fixos do combobox. */
export const COMBOBOX_ATTR = {
  AUTOCOMPLETE_LIST: 'list',
  AUTOCOMPLETE_OFF: 'off',
  OPTION_ID_PREFIX: 'opt',
} as const;

/** Seletor de destino da FK (issue 239): campo de filtro e ações dos botões. */
export const FK_PICK = {
  FIELD: 'fk-pick-filter',
  ACT_CHOOSE: 'fk-pick-choose',
  ACT_CANCEL: 'fk-pick-cancel',
} as const;

/** `kind` devolvido por `fk_target` no Wasm. */
export const FK_TARGET_KIND = {
  INFERRED: 'inferred',
  AMBIGUOUS: 'ambiguous',
  UNAVAILABLE: 'unavailable',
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

/** Origem de uma sugestão do combobox de Tipo. */
export const TYPE_OPTION_KIND = {
  SQL: 'sql',
  ENUM: 'enum',
  USED: 'used',
} as const;
export type TypeOptionKind = (typeof TYPE_OPTION_KIND)[keyof typeof TYPE_OPTION_KIND];

/** Tipos SQL comuns sugeridos no Tipo (mesma lista do Desktop); `descKey` aponta para o texto localizado. */
export const SQL_TYPES: ReadonlyArray<{ value: string; descKey: keyof typeof INSPECTOR_TEXT }> = [
  { value: 'int', descKey: 'TYPE_DESC_INT' },
  { value: 'bigint', descKey: 'TYPE_DESC_BIGINT' },
  { value: 'smallint', descKey: 'TYPE_DESC_SMALLINT' },
  { value: 'serial', descKey: 'TYPE_DESC_SERIAL' },
  { value: 'varchar(255)', descKey: 'TYPE_DESC_VARCHAR' },
  { value: 'text', descKey: 'TYPE_DESC_TEXT' },
  { value: 'boolean', descKey: 'TYPE_DESC_BOOLEAN' },
  { value: 'uuid', descKey: 'TYPE_DESC_UUID' },
  { value: 'timestamp', descKey: 'TYPE_DESC_TIMESTAMP' },
  { value: 'timestamptz', descKey: 'TYPE_DESC_TIMESTAMPTZ' },
  { value: 'date', descKey: 'TYPE_DESC_DATE' },
  { value: 'time', descKey: 'TYPE_DESC_TIME' },
  { value: 'decimal(10,2)', descKey: 'TYPE_DESC_DECIMAL' },
  { value: 'float', descKey: 'TYPE_DESC_FLOAT' },
  { value: 'double', descKey: 'TYPE_DESC_DOUBLE' },
  { value: 'json', descKey: 'TYPE_DESC_JSON' },
  { value: 'jsonb', descKey: 'TYPE_DESC_JSONB' },
  { value: 'bytea', descKey: 'TYPE_DESC_BYTEA' },
];

/** Predefinições de colunas do núcleo (`add_column_preset`); os rótulos são nomes próprios, iguais ao Desktop. */
export const COLUMN_PRESETS: ReadonlyArray<{ id: string; label: string }> = [
  { id: 'uuid_pk', label: 'UUID PK' },
  { id: 'bigint_pk', label: 'BigInt PK' },
  { id: 'timestamps', label: 'Timestamps' },
  { id: 'soft_delete', label: 'Soft Delete' },
];

/** Cardinalidade abreviada (`RefKind` do núcleo) para as linhas de relação. */
export const REF_KIND_SHORT: Readonly<Record<string, string>> = {
  ManyToOne: 'N:1',
  OneToMany: '1:N',
  OneToOne: '1:1',
  ManyToMany: 'N:N',
};

/** `RefKind` que permite criar tabela associativa. */
export const REF_KIND_MANY_TO_MANY = 'ManyToMany';

/** Valor da opção "novo grupo" no select de Grupo (o núcleo escolhe o nome). */
export const GROUP_NEW_VALUE = '__new_group__';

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
  COLUMN_TYPE_DESC: 'Busque um tipo SQL ou enum; texto livre também vale.',
  TYPE_LISTBOX_LABEL: 'Sugestões de tipo',
  TYPE_KIND_ENUM: 'enumeração',
  TYPE_KIND_USED: 'usado no esquema',
  TYPE_NO_MATCH: 'Sem sugestões · Enter aplica o texto digitado',
  TYPE_DESC_INT: 'inteiro de 4 bytes',
  TYPE_DESC_BIGINT: 'inteiro de 8 bytes',
  TYPE_DESC_SMALLINT: 'inteiro de 2 bytes',
  TYPE_DESC_SERIAL: 'autoincremento',
  TYPE_DESC_VARCHAR: 'texto de tamanho variável',
  TYPE_DESC_TEXT: 'texto longo',
  TYPE_DESC_BOOLEAN: 'booleano',
  TYPE_DESC_UUID: 'identificador único',
  TYPE_DESC_TIMESTAMP: 'data e hora',
  TYPE_DESC_TIMESTAMPTZ: 'data/hora com fuso',
  TYPE_DESC_DATE: 'data',
  TYPE_DESC_TIME: 'hora',
  TYPE_DESC_DECIMAL: 'decimal exato',
  TYPE_DESC_FLOAT: 'ponto flutuante',
  TYPE_DESC_DOUBLE: 'precisão dupla',
  TYPE_DESC_JSON: 'JSON',
  TYPE_DESC_JSONB: 'JSON binário',
  TYPE_DESC_BYTEA: 'binário',
  COLUMN_FK_LABEL: 'Chave estrangeira',
  COLUMN_PRESETS_LABEL: 'Predefinições de colunas',
  COLUMN_PRESET_ARIA: 'Adicionar colunas da predefinição',
  COLUMN_FK_HINT: 'Desligar a FK exclui a relação e a coluna FK (desfaça com Ctrl+Z).',
  COLUMN_REFERENCES_LABEL: 'Referencia',
  INVALID_NAME: 'Nome inválido: use letras, números e _.',
  GROUP_NEW: '+ Novo grupo',
  RELATIONS_SECTION: 'Relações',
  RELATIONS_EMPTY: 'Sem relações · use a nova relação abaixo ou arraste entre colunas no diagrama.',
  RELATION_OUT: 'Saída',
  RELATION_IN: 'Entrada',
  DELETE_REF_AND_FK: 'Excluir relação e coluna FK',
  INDEXES_EMPTY: 'Sem índices · a chave primária é indexada automaticamente.',
  INDEX_CHIPS_LABEL: 'Colunas do índice',
  ENUM_REFERENCED_BY: 'Referenciado por',
  ENUM_NOT_REFERENCED: 'Nenhuma coluna referencia este enum.',
  JUNCTION_SECTION: 'Tabela associativa',
  JUNCTION_NAME_LABEL: 'Nome da tabela associativa',
  JUNCTION_NAME_PLACEHOLDER: 'Em branco: nome sugerido automaticamente',
  JUNCTION_CREATE: 'Criar tabela associativa',
  JUNCTION_CONFIRM: 'Criar',
  JUNCTION_CANCEL: 'Cancelar',
  FK_PICK_LABEL: 'Tabela de destino da FK',
  FK_PICK_PLACEHOLDER: 'Filtrar tabelas',
  FK_PICK_CANCEL: 'Cancelar',
  FK_PICK_DRAG_HINT: 'Arraste da coluna até a tabela de destino para criar a FK',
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
  PROPERTIES_SECTION: 'Propriedades customizadas',
  PROPERTIES_EMPTY: 'Sem propriedades customizadas.',
  GROUP_PROPERTIES_SECTION: 'Propriedades do grupo',
  ADD_PROPERTY: '+ Propriedade',
  DELETE_PROPERTY: 'Excluir propriedade',
  PROPERTY_KEY_LABEL: 'Chave da propriedade',
  PROPERTY_VALUE_LABEL: 'Valor da propriedade',
  INVALID_PROPERTY_KEY: 'Chave inválida: vazia, reservada ou já usada.',
  RECORDS_SECTION: 'Dados de exemplo',
  RECORDS_EMPTY: 'Sem dados de exemplo (Records).',
  RECORDS_MORE: 'Só as primeiras linhas aparecem aqui; edite as demais no texto.',
  ADD_RECORD: '+ Linha',
  DELETE_RECORD: 'Excluir linha',
  RECORD_CELL_PLACEHOLDER: 'null',
  COLUMN_ORIGIN_LABEL: 'Herdada do partial',
  DELETE_FROM_PARTIAL: 'Remover do partial',
  HIDE_ONLY_HERE: 'Ocultar só aqui',
} as const;

/** Forma de um dicionário de textos do Properties; `INSPECTOR_TEXT` (pt-BR) é a referência das chaves. */
export type InspectorText = { readonly [K in keyof typeof INSPECTOR_TEXT]: string };

export const INSPECTOR_STATE_KEY = {
  WIDTH: 'inspectorWidth',
  COLLAPSED: 'inspectorCollapsed',
} as const;
