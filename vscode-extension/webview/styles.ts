import { CLS, DRAW, NOTICE, TOOLBAR_METRICS } from './constants.js';

/**
 * Contrato de cores e fontes do diagrama. O mapeamento `--dbm-*` -> `--vscode-*` mora em
 * `theme-tokens.ts` (ticket 05); o renderer só consome estas variáveis. Cores literais só existem
 * como dado (cabeçalho/grupo), nunca aqui.
 */
export const THEME_VAR = {
  CANVAS_BG: '--dbm-canvas-bg',
  GRID: '--dbm-grid',
  CARD_BG: '--dbm-card-bg',
  CARD_BORDER: '--dbm-card-border',
  FG: '--dbm-fg',
  FG_MUTED: '--dbm-fg-muted',
  FOCUS: '--dbm-focus',
  SELECTION_BG: '--dbm-selection-bg',
  EDGE: '--dbm-edge',
  ERROR: '--dbm-error',
  FONT_UI: '--dbm-font-ui',
  FONT_CODE: '--dbm-font-code',
  WIDGET_SHADOW: '--dbm-widget-shadow',
  PK_ICON: '--dbm-pk-icon',
} as const;

/** Variáveis extras da barra de ferramentas (HTML, fora do SVG). */
const TOOLBAR_VAR = {
  FONT_SIZE_UI: '--dbm-font-size-ui',
  WIDGET_BG: '--dbm-widget-bg',
  WIDGET_SHADOW: '--dbm-widget-shadow',
  BUTTON_BG: '--dbm-button-bg',
  BUTTON_FG: '--dbm-button-fg',
  TOOLBAR_HOVER: '--dbm-toolbar-hover',
  INPUT_BG: '--dbm-input-bg',
  INPUT_FG: '--dbm-input-fg',
} as const;

export const THEME_VARS: readonly string[] = Object.values(THEME_VAR);

const v = (name: string): string => `var(${name})`;
const px = (n: number): string => `${n}px`;

const RULES: readonly string[] = [
  `.${CLS.SVG} { display: block; width: 100%; height: 100%; background: ${v(THEME_VAR.CANVAS_BG)};` +
    ` font-family: ${v(THEME_VAR.FONT_UI)}; font-size: ${px(DRAW.FONT_UI)}; user-select: none; touch-action: none; }`,
  `.${CLS.SVG_HAND} { cursor: grab; }`,
  `.${CLS.SVG_PANNING} { cursor: grabbing; }`,
  `.${CLS.WORLD} { transform-origin: 0 0; }`,
  `.${CLS.GRID_DOT} { fill: ${v(THEME_VAR.GRID)}; opacity: ${DRAW.GRID_DOT_OPACITY}; }`,
  `.${CLS.GROUP_BOX} { stroke-dasharray: ${DRAW.GROUP_DASH}; stroke-width: ${DRAW.BORDER_W}; pointer-events: stroke; }`,
  `.${CLS.GROUP_LABEL} { font-size: ${px(DRAW.FONT_SMALL)}; font-weight: ${DRAW.TITLE_WEIGHT}; }`,
  `.${CLS.EDGE} path:not(.${CLS.EDGE_HIT}) { fill: none; stroke: ${v(THEME_VAR.EDGE)}; stroke-width: ${DRAW.EDGE_W}; stroke-opacity: ${DRAW.EDGE_OPACITY}; }`,
  `.${CLS.LINEAGE} path { fill: none; stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.LINEAGE_W}; stroke-linejoin: round; stroke-linecap: round; pointer-events: none; }`,
  `.${CLS.LINEAGE} path:first-child { stroke-dasharray: ${DRAW.LINEAGE_DASH}; stroke-linecap: butt; }`,
  `.${CLS.EDGE_HIT} { stroke: transparent; stroke-width: ${DRAW.EDGE_HIT_W}; fill: none; pointer-events: stroke; }`,
  `.${CLS.EDGE}:hover path:not(.${CLS.EDGE_HIT}) { stroke-opacity: 1; }`,
  `.${CLS.EDGE}.${CLS.SELECTED} path:not(.${CLS.EDGE_HIT}) { stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.SELECTED_EDGE_W}; stroke-opacity: 1; }`,
  `.${CLS.GROUP}.${CLS.SELECTED} .${CLS.GROUP_BOX} { stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.FOCUS_W}; stroke-opacity: 1; }`,
  `.${CLS.DIMMED} { opacity: ${DRAW.DIMMED_OPACITY}; }`,
  `.${CLS.EDGE_LABEL} { fill: ${v(THEME_VAR.FG_MUTED)}; font-size: ${px(DRAW.FONT_SMALL)}; text-anchor: middle; dominant-baseline: central; opacity: 0; pointer-events: none; }`,
  `.${CLS.EDGE}:hover .${CLS.EDGE_LABEL}, .${CLS.EDGE}.${CLS.SELECTED} .${CLS.EDGE_LABEL} { opacity: 1; }`,
  `.${CLS.CARD} { outline: none; filter: drop-shadow(0 ${px(DRAW.CARD_SHADOW_Y)} ${px(DRAW.CARD_SHADOW_BLUR)} ${v(THEME_VAR.WIDGET_SHADOW)}); }`,
  `.${CLS.CARD_BODY} { fill: ${v(THEME_VAR.CARD_BG)}; stroke: ${v(THEME_VAR.CARD_BORDER)}; stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.CARD}:focus-visible .${CLS.CARD_BODY} { stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.FOCUS_W}; }`,
  `.${CLS.CARD}.${CLS.SELECTED} .${CLS.CARD_BODY} { stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.FOCUS_W}; }`,
  `.${CLS.CARD_SEPARATOR} { fill: none; stroke: ${v(THEME_VAR.CARD_BORDER)}; stroke-width: ${DRAW.BORDER_W}; stroke-opacity: ${DRAW.SEPARATOR_OPACITY}; }`,
  `.${CLS.CARD_TITLE} { fill: ${v(THEME_VAR.FG)}; font-weight: ${DRAW.TITLE_WEIGHT}; dominant-baseline: central; }`,
  `.${CLS.CARD_COUNT} { fill: ${v(THEME_VAR.FG_MUTED)}; font-size: ${px(DRAW.FONT_SMALL)}; dominant-baseline: central; }`,
  `.${CLS.ROW_MARK_PK} { fill: ${v(THEME_VAR.PK_ICON)}; }`,
  `.${CLS.ROW_MARK_FK} { fill: none; stroke: ${v(THEME_VAR.FG_MUTED)}; stroke-width: ${DRAW.EDGE_W}; stroke-linecap: round; }`,
  `.${CLS.ROW_NAME} { fill: ${v(THEME_VAR.FG)}; font-family: ${v(THEME_VAR.FONT_CODE)}; font-size: ${px(DRAW.FONT_CODE)}; dominant-baseline: central; }`,
  `.${CLS.ROW_TYPE} { fill: ${v(THEME_VAR.FG_MUTED)}; font-family: ${v(THEME_VAR.FONT_CODE)}; font-size: ${px(DRAW.FONT_CODE)}; dominant-baseline: central; }`,
  // Grupo recolhido: bloco, ligações agrupadas e o contador.
  `.${CLS.BLOCK} { outline: none; filter: drop-shadow(0 ${px(DRAW.CARD_SHADOW_Y)} ${px(DRAW.CARD_SHADOW_BLUR)} ${v(THEME_VAR.WIDGET_SHADOW)}); }`,
  `.${CLS.BLOCK_BODY} { stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.BLOCK}:focus-visible .${CLS.BLOCK_BODY}, .${CLS.BLOCK}.${CLS.SELECTED} .${CLS.BLOCK_BODY} { stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.FOCUS_W}; stroke-opacity: 1; }`,
  `.${CLS.BLOCK_TITLE} { fill: ${v(THEME_VAR.FG)}; font-weight: ${DRAW.TITLE_WEIGHT}; dominant-baseline: central; }`,
  `.${CLS.BLOCK_COUNT} { fill: ${v(THEME_VAR.FG_MUTED)}; font-size: ${px(DRAW.FONT_SMALL)}; dominant-baseline: central; }`,
  `.${CLS.GROUPED_LINK} path { fill: none; stroke: ${v(THEME_VAR.EDGE)}; stroke-width: ${DRAW.GROUPED_LINK_W}; stroke-opacity: ${DRAW.EDGE_OPACITY}; pointer-events: none; }`,
  // Relação única no bloco: cardinalidade sempre visível (a ligação não tem hover nem seleção).
  `.${CLS.GROUPED_LINK} .${CLS.EDGE_LABEL} { opacity: 1; }`,
  `.${CLS.LINK_COUNTER} rect { fill: ${v(THEME_VAR.CARD_BG)}; stroke: ${v(THEME_VAR.CARD_BORDER)}; stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.LINK_COUNTER_TEXT} { fill: ${v(THEME_VAR.FG_MUTED)}; font-size: ${px(DRAW.LINK_COUNTER_FONT)}; text-anchor: middle; dominant-baseline: central; }`,
  `.${CLS.GROUP_TOGGLE} { cursor: pointer; }`,
  `.${CLS.GROUP_TOGGLE} circle { fill: ${v(THEME_VAR.CARD_BG)}; stroke: ${v(THEME_VAR.CARD_BORDER)}; stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.GROUP_TOGGLE}:hover circle { stroke: ${v(THEME_VAR.FOCUS)}; }`,
  `.${CLS.GROUP_TOGGLE_ICON} { fill: none; stroke: ${v(THEME_VAR.FG_MUTED)}; stroke-width: ${DRAW.EDGE_W}; stroke-linecap: round; stroke-linejoin: round; }`,
  // Criar relação, adicionar coluna e retângulo de seleção (só na tela; a exportação omite).
  `.${CLS.PORT} { fill: ${v(THEME_VAR.CARD_BG)}; stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.FOCUS_W}; visibility: hidden; cursor: crosshair; }`,
  `.${CLS.ROW_HIT} { fill: transparent; }`,
  `.${CLS.ROW}:hover .${CLS.PORT}, .${CLS.SVG}.${CLS.SVG_LINKING} .${CLS.PORT} { visibility: visible; }`,
  `.${CLS.ADD_COLUMN} { visibility: hidden; cursor: pointer; }`,
  `.${CLS.ADD_COLUMN} circle { fill: ${v(THEME_VAR.CARD_BG)}; stroke: ${v(THEME_VAR.CARD_BORDER)}; stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.ADD_COLUMN}:hover circle { stroke: ${v(THEME_VAR.FOCUS)}; }`,
  `.${CLS.ADD_COLUMN_ICON} { fill: none; stroke: ${v(THEME_VAR.FG_MUTED)}; stroke-width: ${DRAW.EDGE_W}; stroke-linecap: round; }`,
  `.${CLS.CARD}:hover .${CLS.ADD_COLUMN}, .${CLS.CARD}.${CLS.SELECTED} .${CLS.ADD_COLUMN} { visibility: visible; }`,
  `.${CLS.ROW}.${CLS.LINK_TARGET} .${CLS.ROW_NAME} { fill: ${v(THEME_VAR.FOCUS)}; font-weight: ${DRAW.TITLE_WEIGHT}; }`,
  `.${CLS.CARD}.${CLS.LINK_TARGET} .${CLS.CARD_BODY} { stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.FOCUS_W}; }`,
  `.${CLS.OVERLAY} { pointer-events: none; }`,
  `.${CLS.LINK_GHOST} { stroke: ${v(THEME_VAR.FG_MUTED)}; stroke-width: ${DRAW.FOCUS_W}; stroke-dasharray: ${DRAW.LINK_DASH}; }`,
  `.${CLS.LINK_GHOST}.${CLS.LINK_VALID} { stroke: ${v(THEME_VAR.FOCUS)}; stroke-dasharray: none; }`,
  `.${CLS.MARQUEE} { fill: ${v(THEME_VAR.FOCUS)}; fill-opacity: ${DRAW.MARQUEE_FILL_OPACITY}; stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.SNAP_GUIDE} { stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.BORDER_W}; stroke-dasharray: ${DRAW.LINK_DASH}; }`,
];

/** Uma regra CSS por item (a exportação de imagem filtra as que só valem na tela). */
export const DIAGRAM_STYLE_RULES: readonly string[] = RULES;

/** CSS embutido no `<svg>` do diagrama. */
export const DIAGRAM_STYLESHEET: string = RULES.join('\n');

const T = TOOLBAR_METRICS;

const TOOLBAR_RULES: readonly string[] = [
  `.${CLS.TOOLBAR} { position: absolute; top: ${px(T.OFFSET)}; left: 50%; transform: translateX(-50%); z-index: ${T.Z_INDEX}; display: flex;` +
    ` align-items: center; gap: ${px(T.GAP)}; padding: ${px(T.PADDING)}; border-radius: ${px(T.RADIUS)};` +
    ` border: ${px(DRAW.BORDER_W)} solid ${v(THEME_VAR.CARD_BORDER)};` +
    ` background: ${v(TOOLBAR_VAR.WIDGET_BG)}; box-shadow: 0 ${px(T.SHADOW_Y)} ${px(T.SHADOW_BLUR)} ${px(T.SHADOW_SPREAD)} ${v(TOOLBAR_VAR.WIDGET_SHADOW)};` +
    ` color: ${v(THEME_VAR.FG)}; font-family: ${v(THEME_VAR.FONT_UI)}; font-size: ${v(TOOLBAR_VAR.FONT_SIZE_UI)}; }`,
  `.${CLS.TOOLBAR_GROUP} { display: flex; align-items: center; gap: ${px(T.BUTTON_GAP)}; }`,
  `.${CLS.TOOLBAR_BUTTON} { display: inline-flex; align-items: center; justify-content: center; min-width: ${px(T.BUTTON_SIZE)}; height: ${px(T.BUTTON_SIZE)}; padding: 0 ${px(T.BUTTON_PAD_X)};` +
    ` border: 0; border-radius: ${px(T.BUTTON_RADIUS)}; background: transparent; color: inherit; font: inherit; cursor: pointer; }`,
  `.${CLS.TOOLBAR_BUTTON}:hover { background: ${v(TOOLBAR_VAR.TOOLBAR_HOVER)}; }`,
  `.${CLS.TOOLBAR_BUTTON}:focus-visible { outline: ${px(DRAW.BORDER_W)} solid ${v(THEME_VAR.FOCUS)}; outline-offset: -${px(DRAW.BORDER_W)}; }`,
  `.${CLS.TOOLBAR_BUTTON}.${CLS.TOOLBAR_ACTIVE} { background: ${v(TOOLBAR_VAR.BUTTON_BG)}; color: ${v(TOOLBAR_VAR.BUTTON_FG)}; }`,
  `.${CLS.TOOLBAR_SEPARATOR} { align-self: stretch; width: ${px(DRAW.BORDER_W)}; margin: ${px(T.SEPARATOR_MARGIN)} 0; background: ${v(THEME_VAR.FG_MUTED)}; opacity: ${T.SEPARATOR_OPACITY}; }`,
  // Campo de renomear sobre o cabeçalho do cartão (HTML por cima do `<svg>`).
  `.${CLS.RENAME_INPUT} { position: absolute; z-index: ${T.Z_INDEX}; box-sizing: border-box; margin: 0; padding: 0 ${px(T.BUTTON_PAD_X)};` +
    ` border: ${px(DRAW.BORDER_W)} solid ${v(THEME_VAR.FOCUS)}; border-radius: ${px(T.BUTTON_RADIUS)}; outline: none;` +
    ` background: ${v(TOOLBAR_VAR.INPUT_BG)}; color: ${v(TOOLBAR_VAR.INPUT_FG)}; font-family: ${v(THEME_VAR.FONT_UI)}; font-size: ${px(DRAW.FONT_UI)}; font-weight: ${DRAW.TITLE_WEIGHT}; }`,
  // Aviso curto e não modal no pé do canvas.
  `.${CLS.NOTICE} { position: absolute; left: 50%; bottom: ${px(NOTICE.BOTTOM_PX)}; transform: translateX(-50%); z-index: ${NOTICE.Z_INDEX}; pointer-events: none;` +
    ` padding: ${px(NOTICE.PAD_Y)} ${px(NOTICE.PAD_X)}; border-radius: ${px(NOTICE.RADIUS)}; border: ${px(DRAW.BORDER_W)} solid ${v(THEME_VAR.CARD_BORDER)};` +
    ` background: ${v(TOOLBAR_VAR.WIDGET_BG)}; color: ${v(THEME_VAR.FG)}; font-family: ${v(THEME_VAR.FONT_UI)}; font-size: ${v(TOOLBAR_VAR.FONT_SIZE_UI)}; }`,
  `.${CLS.TOOLBAR_ZOOM} { min-width: ${px(T.ZOOM_MIN_W)}; text-align: center; color: ${v(THEME_VAR.FG_MUTED)}; }`,
];

/** CSS da barra (HTML, fora do `<svg>`): vai num `<style>` dentro da própria barra. */
export const TOOLBAR_STYLESHEET: string = TOOLBAR_RULES.join('\n');
