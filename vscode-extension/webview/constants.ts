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
  CX: 'cx',
  CY: 'cy',
  R: 'r',
  ID: 'id',
  PATTERN_UNITS: 'patternUnits',
  TEXT_ANCHOR: 'text-anchor',
} as const;

export const ROLE = {
  GROUP: 'group',
  IMG: 'img',
} as const;

/** Atributos `data-*` que identificam cada elemento do diagrama (ticket 06 usa para seleção/drag). */
export const DATA = {
  KIND: 'data-kind',
  NAME: 'data-name',
  EDGE: 'data-edge',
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
  GRID: 'dbm-grid',
  GRID_DOT: 'dbm-grid-dot',
  WORLD: 'dbm-world',
  GROUP: 'dbm-group',
  GROUP_BOX: 'dbm-group-box',
  GROUP_LABEL: 'dbm-group-label',
  EDGE: 'dbm-edge',
  EDGE_LABEL: 'dbm-edge-label',
  CARD: 'dbm-card',
  CARD_BODY: 'dbm-card-body',
  CARD_STRIPE: 'dbm-card-stripe',
  CARD_TITLE: 'dbm-card-title',
  CARD_COUNT: 'dbm-card-count',
  CARD_SEPARATOR: 'dbm-card-separator',
  ROW: 'dbm-row',
  ROW_MARK: 'dbm-row-mark',
  ROW_NAME: 'dbm-row-name',
  ROW_TYPE: 'dbm-row-type',
  ENUM: 'dbm-enum',
  SELECTED: 'dbm-selected',
} as const;

/** Tipos de elemento desenhados (valores de `data-kind`). */
export const NODE_KIND = {
  TABLE: 'table',
  ENUM: 'enum',
  GROUP: 'group',
  EDGE: 'edge',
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
  RELATION: 'Relação',
  COLUMN_ONE: 'coluna',
  COLUMN_MANY: 'colunas',
  VALUE_ONE: 'valor',
  VALUE_MANY: 'valores',
  TO: 'para',
} as const;

export const ENUM_KEY_PREFIX = 'enum:';
export const QUALIFIER_SEPARATOR = '.';

// --- Geometria de desenho (o que `layout_metrics()` não cobre) --------------------------------

export const DRAW = {
  /** Espessura da faixa de cor no topo do cabeçalho do cartão. */
  STRIPE_H: 4,
  /** Raio dos cantos do cartão. */
  CARD_RADIUS: 6,
  /** Raio dos cantos da caixa do grupo. */
  GROUP_RADIUS: 8,
  /** Recuo horizontal do conteúdo dentro do cartão. */
  CARD_PAD_X: 12,
  /** Largura reservada ao marcador PK/FK. */
  MARK_W: 22,
  /** Deslocamento do rótulo do grupo dentro da caixa. */
  GROUP_LABEL_X: 12,
  GROUP_LABEL_Y: 18,
  /** Opacidade do preenchimento do grupo (~7%). */
  GROUP_FILL_OPACITY: 0.07,
  /** Padrão tracejado da borda do grupo. */
  GROUP_DASH: '6 4',
  /** Tamanho do passo da grade de pontos (px de mundo). */
  GRID_SIZE: 24,
  GRID_DOT_R: 1,
  /** Fonte (px). */
  FONT_UI: 13,
  FONT_CODE: 12,
  FONT_SMALL: 11,
  /** Espessuras de traço. */
  BORDER_W: 1,
  EDGE_W: 1.5,
  FOCUS_W: 2,
  TITLE_WEIGHT: 600,
} as const;

export const GRID_PATTERN_ID = 'dbm-grid-pattern';
export const GRID_PATTERN_REF = `url(#${GRID_PATTERN_ID})`;

// --- Viewport / navegação ---------------------------------------------------------------------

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
  KEY_DOWN: 'keydown',
  KEY_UP: 'keyup',
  BLUR: 'blur',
} as const;

/** Campos do viewport no sidecar (`<schema>.dbml.layout.json`), iguais aos do Desktop e do canvas-web. */
export const SIDECAR = {
  TABLES: 'tables',
  VIEWPORT: 'viewport',
  ZOOM: 'zoom',
  PAN_X: 'pan_x',
  PAN_Y: 'pan_y',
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
