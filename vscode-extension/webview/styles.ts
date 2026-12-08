import { CLS, DRAW } from './constants.js';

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
  `.${CLS.GRID_DOT} { fill: ${v(THEME_VAR.GRID)}; }`,
  `.${CLS.GROUP_BOX} { stroke-dasharray: ${DRAW.GROUP_DASH}; stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.GROUP_LABEL} { fill: ${v(THEME_VAR.FG_MUTED)}; font-size: ${px(DRAW.FONT_SMALL)}; }`,
  `.${CLS.EDGE} path { fill: none; stroke: ${v(THEME_VAR.EDGE)}; stroke-width: ${DRAW.EDGE_W}; }`,
  `.${CLS.EDGE_LABEL} { fill: ${v(THEME_VAR.FG_MUTED)}; font-size: ${px(DRAW.FONT_SMALL)}; text-anchor: middle; dominant-baseline: central; }`,
  `.${CLS.CARD} { outline: none; }`,
  `.${CLS.CARD_BODY} { fill: ${v(THEME_VAR.CARD_BG)}; stroke: ${v(THEME_VAR.CARD_BORDER)}; stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.CARD}:focus-visible .${CLS.CARD_BODY} { stroke: ${v(THEME_VAR.FOCUS)}; stroke-width: ${DRAW.FOCUS_W}; }`,
  `.${CLS.CARD}.${CLS.SELECTED} .${CLS.CARD_BODY} { fill: ${v(THEME_VAR.SELECTION_BG)}; stroke: ${v(THEME_VAR.FOCUS)}; }`,
  `.${CLS.CARD_SEPARATOR} { fill: none; stroke: ${v(THEME_VAR.CARD_BORDER)}; stroke-width: ${DRAW.BORDER_W}; }`,
  `.${CLS.CARD_TITLE} { fill: ${v(THEME_VAR.FG)}; font-weight: ${DRAW.TITLE_WEIGHT}; dominant-baseline: central; }`,
  `.${CLS.CARD_COUNT} { fill: ${v(THEME_VAR.FG_MUTED)}; font-size: ${px(DRAW.FONT_SMALL)}; dominant-baseline: central; }`,
  `.${CLS.ROW_MARK} { fill: ${v(THEME_VAR.FG_MUTED)}; font-family: ${v(THEME_VAR.FONT_CODE)}; font-size: ${px(DRAW.FONT_SMALL)}; dominant-baseline: central; }`,
  `.${CLS.ROW_NAME} { fill: ${v(THEME_VAR.FG)}; font-family: ${v(THEME_VAR.FONT_CODE)}; font-size: ${px(DRAW.FONT_CODE)}; dominant-baseline: central; }`,
  `.${CLS.ROW_TYPE} { fill: ${v(THEME_VAR.FG_MUTED)}; font-family: ${v(THEME_VAR.FONT_CODE)}; font-size: ${px(DRAW.FONT_CODE)}; dominant-baseline: central; }`,
];

/** Uma regra CSS por item (a exportação de imagem filtra as que só valem na tela). */
export const DIAGRAM_STYLE_RULES: readonly string[] = RULES;

/** CSS embutido no `<svg>` do diagrama. */
export const DIAGRAM_STYLESHEET: string = RULES.join('\n');
