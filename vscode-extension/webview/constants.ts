/**
 * Constantes do componente de webview (sem strings/números mágicos no código).
 * Métricas de cartão (largura, altura de cabeçalho/linha, padding de grupo) NÃO ficam aqui:
 * vêm de `layout_metrics()` do `dbml-wasm` (ADR 0012, D2).
 */

export const LOADING_TEXT = 'Carregando…';
export const PLACEHOLDER_TAG = 'div';
export const ATTR_ROLE = 'role';
export const ROLE_STATUS = 'status';
export const ROLE_ALERT = 'alert';
export const ATTR_CLASS = 'class';
export const WINDOW_MESSAGE_EVENT = 'message';
export const STYLE_TAG = 'style';

/** Classes que o VS Code põe no `<body>` do webview conforme o tema ativo. */
export const BODY_CLASS = {
  LIGHT: 'vscode-light',
  DARK: 'vscode-dark',
  HIGH_CONTRAST: 'vscode-high-contrast',
  HIGH_CONTRAST_LIGHT: 'vscode-high-contrast-light',
} as const;

export const WINDOW_RESIZE_EVENT = 'resize';

// --- SVG --------------------------------------------------------------------------------------

export const SVG_NS = 'http://www.w3.org/2000/svg';
export const SVG_TAG = {
  SVG: 'svg',
  G: 'g',
  RECT: 'rect',
  TEXT: 'text',
  PATH: 'path',
  DEFS: 'defs',
  PATTERN: 'pattern',
  CIRCLE: 'circle',
  LINE: 'line',
  STYLE: 'style',
  TITLE: 'title',
} as const;

export const ATTR = {
  CLASS: 'class',
  ROLE: 'role',
  ARIA_LABEL: 'aria-label',
  ARIA_HIDDEN: 'aria-hidden',
  TABINDEX: 'tabindex',
  TRANSFORM: 'transform',
  D: 'd',
  X: 'x',
  Y: 'y',
  WIDTH: 'width',
  HEIGHT: 'height',
  RX: 'rx',
  FILL: 'fill',
  FILL_OPACITY: 'fill-opacity',
  STROKE: 'stroke',
  STROKE_OPACITY: 'stroke-opacity',
  CX: 'cx',
  CY: 'cy',
  R: 'r',
  X1: 'x1',
  Y1: 'y1',
  X2: 'x2',
  Y2: 'y2',
  ID: 'id',
  PATTERN_UNITS: 'patternUnits',
  TEXT_ANCHOR: 'text-anchor',
} as const;

export const ROLE = {
  GROUP: 'group',
  IMG: 'img',
  BUTTON: 'button',
} as const;

/** Atributos `data-*` que identificam cada elemento do diagrama (ticket 06 usa para seleção/drag). */
export const DATA = {
  KIND: 'data-kind',
  NAME: 'data-name',
  EDGE: 'data-edge',
  /** Linha de coluna (`<g>` da linha) dentro do cartão de tabela. */
  COLUMN: 'data-column',
  /** Alça da coluna que inicia o arraste de relação. */
  PORT: 'data-port',
  /** Botão "+" do cartão: valor = tabela que ganha a coluna. */
  ADD_COLUMN: 'data-add-column',
  /** Botão de recolher/expandir (etiqueta do grupo e bloco): valor = nome do grupo. */
  GROUP_TOGGLE: 'data-group-toggle',
} as const;

export const PATTERN_UNITS_USER_SPACE = 'userSpaceOnUse';
export const TEXT_ANCHOR_END = 'end';
export const TABINDEX_FOCUSABLE = '0';
export const ARIA_TRUE = 'true';
export const SIZE_FULL = '100%';
export const CSS_DISPLAY_NONE = 'none';
export const CSS_DISPLAY_SHOWN = '';

/** Classes CSS do diagrama. */
export const CLS = {
  SVG: 'dbm-diagram',
  SVG_PANNING: 'dbm-panning',
  SVG_HAND: 'dbm-hand',
  SVG_LINKING: 'dbm-linking',
  GRID: 'dbm-grid',
  GRID_DOT: 'dbm-grid-dot',
  WORLD: 'dbm-world',
  GROUP: 'dbm-group',
  GROUP_BOX: 'dbm-group-box',
  GROUP_LABEL: 'dbm-group-label',
  /** Bloco de grupo recolhido e suas partes. */
  BLOCK: 'dbm-block',
  BLOCK_BODY: 'dbm-block-body',
  BLOCK_TITLE: 'dbm-block-title',
  BLOCK_COUNT: 'dbm-block-count',
  /** Botão de recolher/expandir (só na tela). */
  GROUP_TOGGLE: 'dbm-group-toggle',
  GROUP_TOGGLE_ICON: 'dbm-group-toggle-icon',
  /** Ligação agrupada (bloco ↔ tabela ou bloco ↔ bloco) e o selo do contador. */
  GROUPED_LINK: 'dbm-grouped-link',
  LINK_COUNTER: 'dbm-link-counter',
  LINK_COUNTER_TEXT: 'dbm-link-counter-text',
  EDGE: 'dbm-edge',
  EDGE_LABEL: 'dbm-edge-label',
  LINEAGE: 'dbm-lineage',
  CARD: 'dbm-card',
  CARD_BODY: 'dbm-card-body',
  CARD_STRIPE: 'dbm-card-stripe',
  CARD_TITLE: 'dbm-card-title',
  CARD_COUNT: 'dbm-card-count',
  CARD_SEPARATOR: 'dbm-card-separator',
  ROW: 'dbm-row',
  ROW_MARK: 'dbm-row-mark',
  ROW_MARK_PK: 'dbm-row-mark-pk',
  ROW_MARK_FK: 'dbm-row-mark-fk',
  ROW_NAME: 'dbm-row-name',
  ROW_TYPE: 'dbm-row-type',
  ENUM: 'dbm-enum',
  SELECTED: 'dbm-selected',
  DIMMED: 'dbm-dimmed',
  EDGE_HIT: 'dbm-edge-hit',
  OVERLAY: 'dbm-overlay',
  PORT: 'dbm-port',
  ROW_HIT: 'dbm-row-hit',
  ADD_COLUMN: 'dbm-add-column',
  ADD_COLUMN_ICON: 'dbm-add-column-icon',
  LINK_GHOST: 'dbm-link-ghost',
  LINK_VALID: 'is-valid',
  LINK_TARGET: 'dbm-link-target',
  MARQUEE: 'dbm-marquee',
  SNAP_GUIDE: 'dbm-snap-guide',
  RENAME_INPUT: 'dbm-rename-input',
  NOTICE: 'dbm-notice',
  TOOLBAR: 'dbm-toolbar',
  TOOLBAR_GROUP: 'dbm-toolbar-group',
  TOOLBAR_BUTTON: 'dbm-toolbar-button',
  TOOLBAR_SEPARATOR: 'dbm-toolbar-separator',
  TOOLBAR_ZOOM: 'dbm-toolbar-zoom',
  TOOLBAR_ACTIVE: 'is-active',
  CODICON: 'codicon',
} as const;

/** Tipos de elemento desenhados (valores de `data-kind`). */
export const NODE_KIND = {
  TABLE: 'table',
  ENUM: 'enum',
  GROUP: 'group',
  EDGE: 'edge',
  /** Bloco de um grupo recolhido (`data-name` = nome do grupo). */
  BLOCK: 'block',
} as const;
export type NodeKind = (typeof NODE_KIND)[keyof typeof NODE_KIND];

/** Marcadores de coluna (texto, sem ícone de fonte: codicons entram com o tema). */
export const MARK = {
  PK: 'PK',
  FK: 'FK',
} as const;

// --- Textos (aria-label) ----------------------------------------------------------------------

export const LABEL = {
  DIAGRAM: 'Diagrama de banco de dados',
  TABLE: 'Tabela',
  ENUM: 'Enum',
  GROUP: 'Grupo',
  LINEAGE: 'Linhagem',
  RELATION: 'Relação',
  COLUMN_ONE: 'coluna',
  COLUMN_MANY: 'colunas',
  VALUE_ONE: 'valor',
  VALUE_MANY: 'valores',
  TO: 'para',
  ADD_COLUMN: 'Adicionar coluna',
  LINK_PORT: 'Arraste para criar relação',
  RENAME: 'Renomear',
  /** `+12 colunas`: quantas colunas o nível de detalhe do cartão esconde. */
  HIDDEN_PREFIX: '+',
} as const;

export const ENUM_KEY_PREFIX = 'enum:';
export const QUALIFIER_SEPARATOR = '.';

// --- Geometria de desenho (o que `layout_metrics()` não cobre) --------------------------------

export const DRAW = {
  /** Barra vertical de cor à esquerda do título do cartão (protótipo Figma). */
  STRIPE_W: 3,
  STRIPE_H: 14,
  STRIPE_RADIUS: 1.5,
  STRIPE_GAP: 7,
  /** Raio dos cantos do cartão. */
  CARD_RADIUS: 8,
  /** Raio dos cantos da caixa do grupo. */
  GROUP_RADIUS: 10,
  /** Recuo horizontal do conteúdo dentro do cartão. */
  CARD_PAD_X: 12,
  /** Largura reservada ao ícone PK/FK. */
  MARK_W: 18,
  /** Tamanho dos ícones SVG de chave/link (px de mundo). */
  ICON_SIZE: 12,
  /** Deslocamento do rótulo do grupo dentro da caixa. */
  GROUP_LABEL_X: 12,
  GROUP_LABEL_Y: 16,
  /** Opacidades suaves (protótipo Figma). */
  GROUP_FILL_OPACITY: 0.07,
  GROUP_STROKE_OPACITY: 0.4,
  GRID_DOT_OPACITY: 0.35,
  EDGE_OPACITY: 0.65,
  SEPARATOR_OPACITY: 0.4,
  /** Padrão tracejado da borda do grupo. */
  GROUP_DASH: '5 4',
  /** Aresta de linhagem (`Dep`): tracejado, espessura e seta no destino. */
  LINEAGE_DASH: '6 4',
  LINEAGE_W: 1.6,
  LINEAGE_ARROW: 6,
  LINEAGE_ARROW_RATIO: 0.6,
  /** Tamanho do passo da grade de pontos (px de mundo). */
  GRID_SIZE: 24,
  GRID_DOT_R: 0.85,
  /** Fonte (px). */
  FONT_UI: 13,
  FONT_CODE: 12,
  FONT_SMALL: 11,
  /** Espessuras de traço. */
  BORDER_W: 1,
  EDGE_W: 1.25,
  FOCUS_W: 1.5,
  SELECTED_EDGE_W: 2,
  /** Largura do traço invisível que facilita clicar numa aresta fina. */
  EDGE_HIT_W: 12,
  /** Opacidade dos elementos fora da vizinhança no modo foco. */
  DIMMED_OPACITY: 0.25,
  TITLE_WEIGHT: 600,
  /** Alça de coluna (raio, px de mundo) para criar relação. */
  PORT_R: 4.5,
  /** Botão "+" no pé do cartão (raio e meia-haste do sinal). */
  ADD_COLUMN_R: 10,
  ADD_COLUMN_ARM: 4,
  /** Traço da linha-fantasma enquanto o alvo é inválido. */
  LINK_DASH: '6 4',
  /** Preenchimento do retângulo de seleção. */
  MARQUEE_FILL_OPACITY: 0.15,
  /** Campo de renomear sobre o cabeçalho do cartão (px de tela). */
  RENAME_PAD_PX: 4,
  /** Sombra sutil dos cartões. */
  CARD_SHADOW_Y: 4,
  CARD_SHADOW_BLUR: 12,
  /** Bloco de grupo recolhido (tamanho vem do núcleo; aqui só o desenho interno). */
  BLOCK_RADIUS: 16,
  BLOCK_FILL_OPACITY: 0.1,
  BLOCK_STROKE_OPACITY: 0.55,
  BLOCK_TITLE_Y: 28,
  BLOCK_COUNT_FROM_BOTTOM: 20,
  /** Botão de recolher/expandir: raio, recuo da borda direita e meia-largura da seta. */
  GROUP_TOGGLE_R: 9,
  GROUP_TOGGLE_INSET: 20,
  GROUP_TOGGLE_ARM: 4,
  /** Selo do contador da ligação agrupada (mostrado a partir de `LINK_COUNTER_MIN`). */
  LINK_COUNTER_MIN: 2,
  LINK_COUNTER_H: 16,
  LINK_COUNTER_PAD_X: 6,
  LINK_COUNTER_CHAR_W: 6.5,
  LINK_COUNTER_FONT: 10.5,
  GROUPED_LINK_W: 1.4,
} as const;

/** Ícones vetoriais 12×12 de chave (PK) e elo (FK) desenhados nas linhas das tabelas. */
export const COLUMN_ICON_PATH = {
  PK: 'M7.5 1.5a3 3 0 1 0 2.12 5.12L10.5 7.5H9v1.5H7.5v1.5H6L4.62 9.12A3 3 0 0 0 7.5 1.5Zm0 1.5a1 1 0 1 1 0 2 1 1 0 0 1 0-2Z',
  FK: 'M4.5 6h3M3.5 3.5h-1a2.5 2.5 0 0 0 0 5h1M8.5 3.5h1a2.5 2.5 0 0 1 0 5h-1',
} as const;

export const GRID_PATTERN_ID = 'dbm-grid-pattern';
export const GRID_PATTERN_REF = `url(#${GRID_PATTERN_ID})`;

// --- Viewport / navegação ---------------------------------------------------------------------

/** Colunas da tabela criada por "Nova tabela" (`id int [pk]`), para medir o cartão antes da cena. */
export const NEW_TABLE_ROWS = 1;

export const VIEW = {
  ZOOM_MIN: 0.15,
  ZOOM_MAX: 3,
  /** "Ajustar à tela" não amplia além de 100%. */
  FIT_MAX_ZOOM: 1,
  /** Margem em px de tela ao ajustar. */
  FIT_PADDING_PX: 48,
  /** Margem extra (px de tela) do culling, evita "pipoco" na borda ao fazer pan. */
  CULL_MARGIN_PX: 120,
  /** Ganho da roda do mouse (Ctrl+roda): fator = exp(-deltaY * ganho). */
  WHEEL_ZOOM_GAIN: 0.0025,
  /** Pinça do touchpad chega como Ctrl+roda com delta pequeno: precisa de ganho maior. */
  PINCH_ZOOM_GAIN: 0.01,
  PINCH_DELTA_THRESHOLD: 50,
  /** Passo dos botões/zoom por comando (fator multiplicativo). */
  ZOOM_STEP: 1.25,
  /** Tamanho assumido quando o contêiner ainda não tem medida (antes do primeiro layout). */
  FALLBACK_W: 1024,
  FALLBACK_H: 768,
  /** Espera antes de gravar o viewport no sidecar depois do último pan/zoom. */
  SAVE_DEBOUNCE_MS: 500,
} as const;

export const POINTER_BUTTON = {
  PRIMARY: 0,
  MIDDLE: 1,
} as const;

export const KEY_SPACE = ' ';
export const EVENT = {
  WHEEL: 'wheel',
  POINTER_DOWN: 'pointerdown',
  POINTER_MOVE: 'pointermove',
  POINTER_UP: 'pointerup',
  POINTER_CANCEL: 'pointercancel',
  POINTER_LEAVE: 'pointerleave',
  KEY_DOWN: 'keydown',
  KEY_UP: 'keyup',
  BLUR: 'blur',
  CLICK: 'click',
  DBLCLICK: 'dblclick',
  CONTEXT_MENU: 'contextmenu',
  COPY: 'copy',
  CUT: 'cut',
  PASTE: 'paste',
} as const;

/** Campos do viewport no sidecar (`<schema>.dbml.layout.json`), iguais aos do Desktop e do canvas-web. */
export const SIDECAR = {
  TABLES: 'tables',
  VIEWPORT: 'viewport',
  /** Visibilidade da linhagem; ausente = visível (mesma chave do Desktop e do Web). */
  SHOW_LINEAGE: 'show_lineage',
  /** Nível de detalhe dos cartões: `{ "<tabela qualificada>": "keys" | "header" }`; ausente = tudo visível. */
  DETAIL: 'detail',
  /** Metadados por grupo: `{ "<grupo>": { color?, collapsed? } }`; `collapsed: false` não é gravado. */
  GROUPS: 'groups',
  ZOOM: 'zoom',
  PAN_X: 'pan_x',
  PAN_Y: 'pan_y',
} as const;

/** Campos de cada entrada de `groups` no sidecar (mesmos do Desktop e do Web). */
export const SIDECAR_GROUP = {
  COLOR: 'color',
  COLLAPSED: 'collapsed',
} as const;

// --- Ponte com o Wasm -------------------------------------------------------------------------

export const WASM_GLOBAL = 'DbModelingParser';
export const ERROR_NO_PARSER = 'O módulo Wasm (DbModelingParser) não foi carregado.';
export const ERROR_RENDER_PREFIX = 'Não foi possível desenhar o diagrama: ';

// --- Exportar imagem (ticket 11) --------------------------------------------------------------

export const EXPORT_IMAGE = {
  /** Margem em torno dos cartões, em px de mundo. */
  PADDING_PX: 32,
  /** Fator de escala da rasterização (2 = nítido em telas de alta densidade). */
  RASTER_SCALE: 2,
  /** Maior lado do bitmap em px; acima disso a escala diminui (limite dos canvas do navegador). */
  MAX_RASTER_PX: 8192,
  JPEG_QUALITY: 0.92,
  MIME_PNG: 'image/png',
  MIME_JPEG: 'image/jpeg',
  /** `data:` URL do SVG que o `<img>` carrega antes de desenhar no canvas. */
  SVG_DATA_URL_PREFIX: 'data:image/svg+xml;charset=utf-8,',
  DATA_URL_BASE64_SEPARATOR: ',',
  TAG_IMG: 'img',
  TAG_CANVAS: 'canvas',
  CONTEXT_2D: '2d',
  XMLNS: 'xmlns',
  VIEW_BOX: 'viewBox',
  XML_PROLOG: '<?xml version="1.0" encoding="UTF-8"?>\n',
  /** Caracteres que viram entidade ao serializar o SVG. */
  XML_ESCAPE_PATTERN: /[&<>"]/g,
} as const;

export const XML_ESCAPES: Readonly<Record<string, string>> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
};

/** Regras do CSS do diagrama que só valem na tela (câmera, grade, foco, seleção) e não vão no arquivo. */
export const EXPORT_OMITTED_RULE_MARKERS: readonly string[] = [
  `.${CLS.SVG} `,
  `.${CLS.SVG_HAND}`,
  `.${CLS.SVG_PANNING}`,
  `.${CLS.WORLD}`,
  `.${CLS.GRID_DOT}`,
  ':focus-visible',
  `.${CLS.SELECTED}`,
  `.${CLS.OVERLAY}`,
  `.${CLS.PORT}`,
  `.${CLS.ROW_HIT}`,
  `.${CLS.ADD_COLUMN}`,
  `.${CLS.LINK_GHOST}`,
  `.${CLS.LINK_TARGET}`,
  `.${CLS.MARQUEE}`,
  `.${CLS.SNAP_GUIDE}`,
  `.${CLS.GROUP_TOGGLE}`,
];

export const EXPORT_ERROR = {
  NO_SCENE: 'Não há diagrama pronto para exportar.',
  IMAGE_LOAD: 'Não foi possível carregar o SVG para rasterizar.',
  NO_CANVAS: 'O navegador do webview não criou o canvas de exportação.',
  EMPTY_IMAGE: 'A rasterização devolveu uma imagem vazia.',
} as const;

/** Cores usadas só quando uma variável `--dbm-*` não resolve (ex.: fora do VS Code). */
export const EXPORT_THEME_FALLBACK: Readonly<Record<string, string>> = {
  '--dbm-canvas-bg': 'white',
  '--dbm-grid': 'gainsboro',
  '--dbm-card-bg': 'whitesmoke',
  '--dbm-card-border': 'silver',
  '--dbm-fg': 'black',
  '--dbm-fg-muted': 'dimgray',
  '--dbm-focus': 'dodgerblue',
  '--dbm-selection-bg': 'lavender',
  '--dbm-edge': 'gray',
  '--dbm-error': 'crimson',
  '--dbm-font-ui': 'sans-serif',
  '--dbm-font-code': 'monospace',
};

// --- Interação (seleção, arrasto, teclado, barra) ----------------------------------------------

export const INTERACTION = {
  /** Movimento mínimo (px de tela) para um clique virar arrasto. */
  DRAG_THRESHOLD_PX: 4,
  /** Quantos saltos de relação o modo foco mostra, em ordem de ciclo (0 = desligado). */
  FOCUS_HOPS: [0, 1, 2] as readonly number[],
  /** Agrupa mudanças rápidas de zoom antes de avisar o host (`status`). */
  STATUS_DEBOUNCE_MS: 120,
  /** Fator -> percentual exibido na barra. */
  PERCENT: 100,
} as const;

/** `KeyboardEvent.key` / `.code` que o canvas trata. */
export const KEY = {
  ESCAPE: 'Escape',
  ENTER: 'Enter',
  F2: 'F2',
  DELETE: 'Delete',
  BACKSPACE: 'Backspace',
  ARROW_UP: 'ArrowUp',
  ARROW_DOWN: 'ArrowDown',
  ARROW_LEFT: 'ArrowLeft',
  ARROW_RIGHT: 'ArrowRight',
  DIGIT_1_CODE: 'Digit1',
  A: 'a',
  C: 'c',
  D: 'd',
  K: 'k',
  Y: 'y',
  Z: 'z',
} as const;

/** Direção de navegação por setas (vetor unitário no plano de tela). */
export const DIRECTION = {
  UP: { x: 0, y: -1 },
  DOWN: { x: 0, y: 1 },
  LEFT: { x: -1, y: 0 },
  RIGHT: { x: 1, y: 0 },
} as const;
export type Direction = (typeof DIRECTION)[keyof typeof DIRECTION];

/** Peso do desvio lateral ao escolher o cartão vizinho (quanto maior, mais "em linha reta"). */
export const NAV_CROSS_AXIS_WEIGHT = 2;

// --- HTML da barra de ferramentas --------------------------------------------------------------

export const HTML_TAG = {
  DIV: 'div',
  INPUT: 'input',
  BUTTON: 'button',
  SPAN: 'span',
  STYLE: 'style',
} as const;

export const HTML_ATTR = {
  TITLE: 'title',
  TYPE: 'type',
  ARIA_PRESSED: 'aria-pressed',
  ARIA_ORIENTATION: 'aria-orientation',
  ARIA_LIVE: 'aria-live',
  DATA_ACTION: 'data-action',
} as const;

export const ROLE_TOOLBAR = 'toolbar';
export const ROLE_SEPARATOR = 'separator';
export const BUTTON_TYPE = 'button';
export const ORIENTATION_VERTICAL = 'vertical';
export const ARIA_LIVE_POLITE = 'polite';
export const ARIA_FALSE = 'false';
export const TOOLBAR_LABEL = 'Ferramentas do diagrama';
export const ZOOM_LABEL = 'Zoom';
export const SHORTCUT_OPEN = ' (';
export const SHORTCUT_CLOSE = ')';
export const PERCENT_SIGN = '%';

/** Mensagens de console (erros de edição não bloqueiam o diagrama). */
export const ERROR_EDIT_PREFIX = 'Não foi possível editar o diagrama: ';

// --- Edição: comandos semânticos do `dbml-wasm` (`apply_command`) ------------------------------

/** Valor inicial das células de uma linha nova de `Records`. */
export const NULL_LITERAL = 'null';
/** Linhas de `Records` mostradas no Properties. */
export const RECORDS_PAGE_SIZE = 50;

export const EDIT_ACTION = {
  ADD_TABLE: 'add_table',
  DELETE_TABLES: 'delete_tables',
  RENAME_TABLE: 'rename_table',
  SET_TABLE_COLOR: 'set_table_color',
  SET_TABLE_NOTE: 'set_table_note',
  ADD_COLUMN: 'add_column',
  ADD_COLUMN_PRESET: 'add_column_preset',
  CREATE_JUNCTION_TABLE: 'create_junction_table',
  DELETE_COLUMN: 'delete_column',
  RENAME_COLUMN: 'rename_column',
  SET_COLUMN_TYPE: 'set_column_type',
  SET_COLUMN_FLAG: 'set_column_flag',
  ADD_FK_REF: 'add_fk_ref',
  SET_COLUMN_DEFAULT: 'set_column_default',
  SET_COLUMN_CHECK: 'set_column_check',
  SET_COLUMN_NOTE: 'set_column_note',
  ADD_INDEX: 'add_index',
  UPDATE_INDEX: 'update_index',
  DELETE_INDEX: 'delete_index',
  ADD_ENUM: 'add_enum',
  DELETE_ENUM: 'delete_enum',
  RENAME_ENUM: 'rename_enum',
  ADD_ENUM_VALUE: 'add_enum_value',
  DELETE_ENUM_VALUE: 'delete_enum_value',
  RENAME_ENUM_VALUE: 'rename_enum_value',
  REORDER_ENUM_VALUE: 'reorder_enum_value',
  ADD_REF: 'add_ref',
  DELETE_REF: 'delete_ref',
  UPDATE_REF: 'update_ref',
  GROUP_TABLES: 'group_tables',
  UNGROUP_TABLE: 'ungroup_table',
  UNGROUP_TABLES: 'ungroup_tables',
  ADD_CUSTOM_PROPERTY: 'add_custom_property',
  SET_CUSTOM_PROPERTY: 'set_custom_property',
  RENAME_CUSTOM_PROPERTY: 'rename_custom_property',
  ADD_RECORD_ROW: 'add_record_row',
  DELETE_RECORD_ROW: 'delete_record_row',
  UPDATE_RECORD_CELL: 'update_record_cell',
  DELETE_INHERITED_COLUMN: 'delete_inherited_column',
  MOVE_COLUMN: 'move_column',
  PASTE_TABLES: 'paste_tables',
  DUPLICATE_TABLES: 'duplicate_tables',
} as const;

/** `RefKind` do núcleo -> operador DBML (descrição da relação na árvore Relationships). */
export const REF_KIND_OPERATOR: Readonly<Record<string, string>> = {
  ManyToOne: '>',
  OneToMany: '<',
  OneToOne: '-',
  ManyToMany: '<>',
};

/** Medidas da barra flutuante centralizada no topo (px, exceto onde indicado). */
export const TOOLBAR_METRICS = {
  OFFSET: 12,
  Z_INDEX: 2,
  GAP: 4,
  PADDING: 4,
  RADIUS: 6,
  SHADOW_Y: 4,
  SHADOW_BLUR: 16,
  SHADOW_SPREAD: 0,
  BUTTON_GAP: 2,
  BUTTON_SIZE: 28,
  BUTTON_PAD_X: 4,
  BUTTON_RADIUS: 4,
  SEPARATOR_MARGIN: 4,
  SEPARATOR_OPACITY: 0.35,
  ZOOM_MIN_W: 42,
} as const;

// --- Sala ao vivo: presença dos outros participantes (ADR 0013) --------------------------------

/** Classes da camada de presença (HTML por cima do `<svg>`, sem eventos de ponteiro). */
export const COLLAB_CLS = {
  LAYER: 'dbm-collab-layer',
  CURSOR: 'dbm-collab-cursor',
  CURSOR_ARROW: 'dbm-collab-cursor-arrow',
  CURSOR_NAME: 'dbm-collab-cursor-name',
  HALO: 'dbm-collab-halo',
  HALO_TAG: 'dbm-collab-halo-tag',
  BADGE: 'dbm-collab-badge',
} as const;

/** Medidas e ritmo da presença (px de tela, exceto onde indicado). */
export const COLLAB_DRAW = {
  /** Halo de 2 px na cor do participante em volta da tabela selecionada/arrastada por ele. */
  HALO_W: 2,
  HALO_GAP: 3,
  HALO_RADIUS: 8,
  ARROW_W: 12,
  ARROW_H: 16,
  NAME_OFFSET_X: 12,
  NAME_OFFSET_Y: 14,
  NAME_MAX_CHARS: 18,
  PILL_PAD_X: 6,
  PILL_PAD_Y: 1,
  PILL_RADIUS: 8,
  PILL_FONT: 11,
  /** Texto sobre a cor do participante (a paleta é de tons médios; o tema dá o claro do botão). */
  PILL_FG: 'var(--vscode-button-foreground)',
  BADGE_OFFSET: 12,
  /** Abaixo da barra flutuante (`TOOLBAR_METRICS.Z_INDEX`). */
  LAYER_Z: 1,
  /** Fração do caminho até o alvo por quadro (LERP), igual ao Desktop/Web. */
  LERP_FACTOR: 0.3,
  /** Distância (px de mundo) abaixo da qual o cursor encaixa no alvo. */
  LERP_EPSILON: 0.25,
  /** Quadro de reserva quando não há `requestAnimationFrame`. */
  FRAME_FALLBACK_MS: 16,
  /** Throttle do cursor/seleção/viewport enviados ao host. */
  PRESENCE_THROTTLE_MS: 50,
} as const;

/** Forma da seta do cursor (CSS `clip-path`). */
export const COLLAB_ARROW_CLIP = 'polygon(0 0, 0 100%, 32% 74%, 100% 74%)';
export const COLLAB_ELLIPSIS = '…';

export const COLLAB_LABEL = {
  READ_ONLY: 'Somente leitura (Viewer)',
  following: (name: string) => `Seguindo ${name}`,
} as const;

// --- Edição básica: área de transferência, menu de contexto, movimento, alinhar e detalhe ----------------

/** Tipo MIME do texto que vai e vem da área de transferência (o DBML das tabelas copiadas). */
export const CLIPBOARD_MIME = 'text/plain';

/** Aviso curto e não modal desenhado sobre o canvas. */
export const NOTICE = {
  /** Quanto o aviso fica na tela. */
  DURATION_MS: 3000,
  PASTE_NO_TABLES: 'A área de transferência não tem tabelas DBML.',
  CLIPBOARD_UNAVAILABLE: 'Não foi possível copiar as tabelas.',
  /** Distância do aviso até a borda inferior (px). */
  BOTTOM_PX: 16,
  Z_INDEX: 3,
  PAD_Y: 4,
  PAD_X: 10,
  RADIUS: 4,
} as const;

/** Passo do movimento por teclado (unidades de mundo): `Alt+seta` anda `STEP`; `Alt+Shift+seta`, `FINE`. */
export const NUDGE = {
  STEP: 8,
  FINE: 1,
} as const;

/** Máximo de movimentos de posição mantidos na pilha local de desfazer (Alt+seta e Alinhar/Distribuir). */
export const POSITION_UNDO_LIMIT = 50;

/** `MouseEvent.button` do botão direito (0 ou outro valor indica menu disparado pelo teclado). */
export const MOUSE_BUTTON_SECONDARY = 2;

/** Nível de detalhe do cartão (os mesmos ids canônicos do sidecar e do `Session.set_detail` do núcleo). */
export const DETAIL_LEVEL = {
  FULL: 'full',
  KEYS: 'keys_only',
  HEADER: 'collapsed',
} as const;
export type DetailLevel = (typeof DETAIL_LEVEL)[keyof typeof DETAIL_LEVEL];

/** Aliases legados aceitos na leitura do sidecar (`keys` → `keys_only`, `header` → `collapsed`). */
export const DETAIL_LEGACY = {
  KEYS: 'keys',
  HEADER: 'header',
} as const;

export const DETAIL_FIELD = {
  DEFAULT: 'default',
  TABLES: 'tables',
} as const;

export const SNAP_AXIS = {
  VERTICAL: 'vertical',
  HORIZONTAL: 'horizontal',
} as const;

export const DETAIL_ALIASES: Readonly<Record<string, DetailLevel>> = {
  [DETAIL_LEVEL.FULL]: DETAIL_LEVEL.FULL,
  [DETAIL_LEVEL.KEYS]: DETAIL_LEVEL.KEYS,
  [DETAIL_LEGACY.KEYS]: DETAIL_LEVEL.KEYS,
  [DETAIL_LEVEL.HEADER]: DETAIL_LEVEL.HEADER,
  [DETAIL_LEGACY.HEADER]: DETAIL_LEVEL.HEADER,
};

/** Próximo nível ao alternar (mesma ordem de `DetailLevel::next` do núcleo). */
export const DETAIL_NEXT: Readonly<Record<DetailLevel, DetailLevel>> = {
  [DETAIL_LEVEL.FULL]: DETAIL_LEVEL.KEYS,
  [DETAIL_LEVEL.KEYS]: DETAIL_LEVEL.HEADER,
  [DETAIL_LEVEL.HEADER]: DETAIL_LEVEL.FULL,
};

/** Ids de `arrange_cards(cards, how)` do `dbml-wasm`. */
export const ARRANGE = {
  LEFT: 'left',
  CENTER_X: 'center_x',
  RIGHT: 'right',
  TOP: 'top',
  CENTER_Y: 'center_y',
  BOTTOM: 'bottom',
  DISTRIBUTE_X: 'distribute_x',
  DISTRIBUTE_Y: 'distribute_y',
} as const;
export type ArrangeHow = (typeof ARRANGE)[keyof typeof ARRANGE];

/** Mínimo de tabelas selecionadas para alinhar e para distribuir (`layout::DISTRIBUTE_MIN`). */
export const ARRANGE_MIN_TABLES = 2;
export const DISTRIBUTE_MIN_TABLES = 3;

/**
 * Menu do botão direito nativo do VS Code: o webview só anota o elemento clicado com
 * `data-vscode-context` (JSON) e o `contributes.menus["webview/context"]` do `package.json` decide
 * o que mostrar. As seções e as chaves abaixo aparecem nos `when` do manifesto.
 */
export const CONTEXT_MENU = {
  /** Atributo lido pelo VS Code ao abrir o menu (sobe pelos ancestrais do alvo do clique). */
  ATTR: 'data-vscode-context',
  /** Chave que o VS Code usa para escolher o menu (`webviewSection` nos `when`). */
  SECTION_KEY: 'webviewSection',
  /** Esconde Recortar/Copiar/Colar padrão do navegador. */
  PREVENT_DEFAULT_KEY: 'preventDefaultContextMenuItems',
  SECTION: {
    TABLE: 'dbmodelingTable',
    CANVAS: 'dbmodelingCanvas',
    OTHER: 'dbmodelingOther',
    /** Moldura de um grupo expandido. */
    GROUP: 'dbmodelingGroup',
    /** Bloco de um grupo recolhido. */
    BLOCK: 'dbmodelingBlock',
  },
  /** O diagrama tem algum grupo com tabelas (habilita "Grupos: recolher/expandir todos"). */
  HAS_GROUPS_KEY: 'dbmodelingHasGroups',
  /** Quantas tabelas estão selecionadas (alinhar exige 2+, distribuir 3+). */
  TABLE_COUNT_KEY: 'dbmodelingTableCount',
  /** Alguma tabela selecionada pertence a um grupo (habilita "Desagrupar"). */
  GROUPED_KEY: 'dbmodelingGrouped',
  /** Viewer da sala: o menu esconde o que altera. */
  READ_ONLY_KEY: 'dbmodelingReadOnly',
} as const;

/** `GroupedLink.kind` do núcleo: relação ou linhagem (`Dep`). */
export const GROUPED_LINK_KIND = {
  RELATION: 'relation',
  LINEAGE: 'lineage',
} as const;

/** Rótulos de cardinalidade (origem, destino) de cada `RelationKind` do núcleo, como nas arestas comuns. */
export const CARDINALITY_ENDS: Readonly<Record<string, readonly [string, string]>> = {
  ManyToOne: ['N', '1'],
  OneToMany: ['1', 'N'],
  OneToOne: ['1', '1'],
  ManyToMany: ['N', 'N'],
};

/** Posição do rótulo de cardinalidade em relação à ponta da rota (mesmo recuo do núcleo). */
export const CARDINALITY_LABEL = {
  /** Recuo horizontal na ponta de saída, para fora do cartão (`* lado`). */
  START_DX: 14,
  /** Recuo horizontal na ponta de chegada (`* lado`). */
  END_DX: 6,
  /** Acima da linha. */
  DY: 15,
} as const;

/** `NodeRef.kind` do núcleo para a ponta que é um bloco. */
export const NODE_REF_BLOCK = 'group_block';

/** Textos do recolhimento de grupos no canvas, nos dois idiomas da extensão. */
export interface GroupCollapseText {
  /** `{n} tabela(s)` no bloco. */
  tables(count: number): string;
  /** Rótulo acessível do bloco: nome, quantidade e estado. */
  blockLabel(group: string, count: number): string;
  COLLAPSE: string;
  EXPAND: string;
  /** Contador da ligação agrupada (rótulo acessível). */
  linkLabel(count: number): string;
  /** Dica ao soltar uma relação em um bloco. */
  LINK_ON_BLOCK: string;
}

export const GROUP_COLLAPSE_TEXT_PT: GroupCollapseText = {
  tables: (n) => `${n} ${n === 1 ? 'tabela' : 'tabelas'}`,
  blockLabel: (group, n) => `Grupo recolhido ${group}, ${n} ${n === 1 ? 'tabela' : 'tabelas'}. Enter expande`,
  COLLAPSE: 'Recolher grupo',
  EXPAND: 'Expandir grupo',
  linkLabel: (n) => `${n} relações agrupadas`,
  LINK_ON_BLOCK: 'Não dá para ligar a um grupo recolhido: expanda o grupo (Enter ou Shift+K) e solte na tabela.',
};

export const GROUP_COLLAPSE_TEXT_EN: GroupCollapseText = {
  tables: (n) => `${n} ${n === 1 ? 'table' : 'tables'}`,
  blockLabel: (group, n) => `Collapsed group ${group}, ${n} ${n === 1 ? 'table' : 'tables'}. Enter expands`,
  COLLAPSE: 'Collapse group',
  EXPAND: 'Expand group',
  linkLabel: (n) => `${n} grouped relationships`,
  LINK_ON_BLOCK: 'You cannot link to a collapsed group: expand it (Enter or Shift+K) and drop on the table.',
};

/** Prefixo de idioma (`<html lang>`) que usa os textos em português. */
export const PT_LANG_PREFIX = 'pt';

/** Aviso quando a relação solta fora de uma coluna não acha a PK única do destino (issue 307). */
export const LINK_NEEDS_COLUMN_PT = (table: string): string => `${table} não tem PK de uma coluna só: solte a relação numa coluna`;
export const LINK_NEEDS_COLUMN_EN = (table: string): string => `${table} has no single-column primary key: drop the relationship on a column`;

/** Aviso de PK ausente no idioma da página (`pt*` = português; o resto, inglês). */
export const linkNeedsColumnText = (lang: string | undefined, table: string): string =>
  ((lang ?? '').toLowerCase().startsWith(PT_LANG_PREFIX) ? LINK_NEEDS_COLUMN_PT : LINK_NEEDS_COLUMN_EN)(table);

/** Textos do recolhimento para o idioma da página (`pt*` = português; o resto, inglês). */
export const groupCollapseText = (lang: string | undefined): GroupCollapseText =>
  (lang ?? '').toLowerCase().startsWith(PT_LANG_PREFIX) ? GROUP_COLLAPSE_TEXT_PT : GROUP_COLLAPSE_TEXT_EN;
