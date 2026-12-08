import { INSPECTOR_CLS as C, INSPECTOR_METRICS as M } from './inspector-constants.js';
import { THEME_TOKEN as T } from './theme-tokens.js';

const v = (token: string): string => `var(${token})`;
const px = (n: number): string => `${n}px`;

const INSPECTOR_RULES: readonly string[] = [
  `.${C.PANEL} { position: absolute; top: 0; right: 0; bottom: 0; z-index: ${M.Z_INDEX}; display: flex; flex-direction: column;` +
    ` background: ${v(T.WIDGET_BG)}; border-left: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)};` +
    ` color: ${v(T.FG)}; font-family: ${v(T.FONT_UI)}; font-size: ${v(T.FONT_SIZE_UI)}; box-sizing: border-box; }`,
  `.${C.PANEL}.${C.PANEL_COLLAPSED} { width: ${px(M.COLLAPSED_WIDTH)} !important; }`,
  `.${C.PANEL}.${C.PANEL_COLLAPSED} .${C.BODY}, .${C.PANEL}.${C.PANEL_COLLAPSED} .${C.HEADER_TITLE}, .${C.PANEL}.${C.PANEL_COLLAPSED} .${C.RESIZER} { display: none; }`,
  `.${C.RESIZER} { position: absolute; top: 0; left: -${px(M.RESIZE_HANDLE_W / 2)}; bottom: 0; width: ${px(M.RESIZE_HANDLE_W)}; cursor: ew-resize; }`,
  `.${C.HEADER} { display: flex; align-items: center; justify-content: space-between; gap: ${px(M.GAP_SM)};` +
    ` padding: ${px(M.GAP_SM)} ${px(M.PAD)}; border-bottom: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; }`,
  `.${C.HEADER_TITLE} { margin: 0; font-size: ${px(M.FONT_SM)}; font-weight: 600; text-transform: uppercase; letter-spacing: 0.04em; color: ${v(T.FG_MUTED)}; }`,
  `.${C.TOGGLE} { border: 0; border-radius: ${px(M.RADIUS)}; background: transparent; color: ${v(T.FG)}; cursor: pointer; padding: 0 ${px(M.GAP_XS)}; }`,
  `.${C.TOGGLE}:hover { background: ${v(T.TOOLBAR_HOVER)}; }`,
  `.${C.TOGGLE}:focus-visible { outline: ${px(M.BORDER_W)} solid ${v(T.FOCUS)}; }`,
  `.${C.BODY} { flex: 1; height: 100%; box-sizing: border-box; overflow-y: auto; padding: ${px(M.PAD)}; display: flex; flex-direction: column; gap: ${px(M.GAP)}; }`,
  `.${C.EMPTY} { display: flex; flex-direction: column; gap: ${px(M.GAP)}; padding: ${px(M.PAD)} 0; }`,
  `.${C.EMPTY_TEXT} { margin: 0; color: ${v(T.FG_MUTED)}; line-height: 1.4; }`,
  `.${C.EMPTY_ACTIONS} { display: flex; flex-direction: column; align-items: stretch; gap: ${px(M.GAP_SM)}; }`,
  `.${C.SECTION} { display: flex; flex-direction: column; gap: ${px(M.GAP_SM)}; padding-bottom: ${px(M.GAP)}; border-bottom: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; }`,
  `.${C.SECTION}:last-child { border-bottom: 0; padding-bottom: 0; }`,
  `.${C.SECTION_HEADER} { display: flex; align-items: center; justify-content: space-between; gap: ${px(M.GAP_SM)}; }`,
  `.${C.SECTION_TITLE} { margin: 0; font-size: ${px(M.FONT_SM)}; font-weight: 600; text-transform: uppercase; letter-spacing: 0.04em; color: ${v(T.FG_MUTED)}; }`,
  `.${C.FIELD} { display: flex; flex-direction: column; gap: ${px(M.GAP_XS)}; }`,
  `.${C.LABEL} { font-weight: 500; color: ${v(T.FG)}; }`,
  `.${C.DESC} { font-size: ${px(M.FONT_SM)}; color: ${v(T.FG_MUTED)}; }`,
  `.${C.INPUT}, .${C.SELECT}, .${C.TEXTAREA} { width: 100%; box-sizing: border-box; padding: ${px(M.INPUT_PAD_Y)} ${px(M.INPUT_PAD_X)};` +
    ` border: ${px(M.BORDER_W)} solid ${v(T.INPUT_BORDER)}; border-radius: ${px(M.RADIUS)};` +
    ` background: ${v(T.INPUT_BG)}; color: ${v(T.INPUT_FG)}; font-family: ${v(T.FONT_UI)}; font-size: ${v(T.FONT_SIZE_UI)}; }`,
  `.${C.TEXTAREA} { resize: vertical; font-family: ${v(T.FONT_UI)}; }`,
  `.${C.INPUT}:focus-visible, .${C.SELECT}:focus-visible, .${C.TEXTAREA}:focus-visible { outline: ${px(M.BORDER_W)} solid ${v(T.FOCUS)}; outline-offset: -${px(M.BORDER_W)}; }`,
  `.${C.SWATCHES} { display: flex; flex-wrap: wrap; align-items: center; gap: ${px(M.GAP_XS)}; }`,
  `.${C.SWATCH} { width: ${px(M.SWATCH_SIZE)}; height: ${px(M.SWATCH_SIZE)}; border-radius: ${px(M.RADIUS)}; border: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; cursor: pointer; padding: 0; }`,
  `.${C.SWATCH}.${C.SWATCH_ACTIVE} { outline: ${px(M.BORDER_W * 2)} solid ${v(T.FOCUS)}; outline-offset: ${px(M.BORDER_W)}; }`,
  `.${C.SWATCH_RESET} { border: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; border-radius: ${px(M.RADIUS)}; background: transparent; color: ${v(T.FG_MUTED)}; font: inherit; font-size: ${px(M.FONT_SM)}; padding: 1px ${px(M.GAP_SM)}; cursor: pointer; }`,
  `.${C.BUTTON_PRIMARY} { width: 100%; border: 0; border-radius: ${px(M.RADIUS)}; padding: ${px(M.BUTTON_PAD_Y)} ${px(M.BUTTON_PAD_X)}; background: ${v(T.BUTTON_BG)}; color: ${v(T.BUTTON_FG)}; font: inherit; cursor: pointer; text-align: center; }`,
  `.${C.BUTTON_PRIMARY}:hover { background: ${v(T.BUTTON_HOVER_BG)}; }`,
  `.${C.BUTTON_PRIMARY}:focus-visible { outline: ${px(M.BORDER_W)} solid ${v(T.FOCUS)}; outline-offset: ${px(M.BORDER_W)}; }`,
  `.${C.BUTTON_SECONDARY} { border: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; border-radius: ${px(M.RADIUS)}; padding: 2px ${px(M.GAP_SM)}; background: transparent; color: ${v(T.FG)}; font: inherit; font-size: ${px(M.FONT_SM)}; cursor: pointer; }`,
  `.${C.BUTTON_SECONDARY}:hover { background: ${v(T.HOVER_BG)}; }`,
  `.${C.BUTTON_LINK} { align-self: flex-start; border: 0; padding: 0; background: transparent; color: ${v(T.FOCUS)}; font: inherit; cursor: pointer; }`,
  `.${C.BUTTON_LINK}:hover { text-decoration: underline; }`,
  `.${C.BUTTON_ICON} { border: 0; border-radius: ${px(M.RADIUS)}; padding: 1px ${px(M.GAP_XS)}; background: transparent; color: ${v(T.FG_MUTED)}; font: inherit; cursor: pointer; }`,
  `.${C.BUTTON_ICON}:hover { background: ${v(T.TOOLBAR_HOVER)}; color: ${v(T.FG)}; }`,
  `.${C.LIST} { display: flex; flex-direction: column; gap: ${px(M.GAP_XS)}; }`,
  `.${C.LIST_ITEM} { display: flex; align-items: center; justify-content: space-between; gap: ${px(M.GAP_XS)}; padding: ${px(M.GAP_XS)} ${px(M.GAP_SM)}; border-radius: ${px(M.RADIUS)}; border: ${px(M.BORDER_W)} solid transparent; cursor: pointer; }`,
  `.${C.LIST_ITEM}:hover { background: ${v(T.HOVER_BG)}; }`,
  `.${C.LIST_ITEM}.${C.LIST_ITEM_ACTIVE} { background: ${v(T.SELECTION_BG)}; border-color: ${v(T.FOCUS)}; }`,
  `.${C.FLAGS} { display: flex; flex-wrap: wrap; gap: ${px(M.GAP_SM)}; }`,
  `.${C.FLAG} { display: inline-flex; align-items: center; gap: ${px(M.GAP_XS)}; font-size: ${px(M.FONT_SM)}; cursor: pointer; }`,
  `.${C.SUBFORM} { display: flex; flex-direction: column; gap: ${px(M.GAP_SM)}; padding: ${px(M.GAP_SM)}; border: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; border-radius: ${px(M.RADIUS)}; }`,
  `.${C.INLINE_ROW} { display: flex; align-items: center; gap: ${px(M.GAP_XS)}; }`,
  `.${C.ENTITY_HEADER} { display: flex; align-items: center; gap: ${px(M.GAP_SM)}; }`,
  `.${C.ENTITY_ICON} { flex: none; font-size: ${px(M.ICON_SIZE)}; color: ${v(T.FG_MUTED)}; }`,
  `.${C.ENTITY_NAME} { flex: 1; min-width: 0; width: auto; font-weight: 600; background: transparent; border-color: transparent; }`,
  `.${C.ENTITY_NAME}:hover { border-color: ${v(T.INPUT_BORDER)}; }`,
  `.${C.ENTITY_KIND} { flex: none; font-size: ${px(M.FONT_SM)}; color: ${v(T.FG_MUTED)}; }`,
  `.${C.COUNT} { padding: 0 ${px(M.COUNT_PAD_X)}; border-radius: ${px(M.COUNT_RADIUS)}; background: ${v(T.HOVER_BG)}; font-size: ${px(M.FONT_SM)}; color: ${v(T.FG_MUTED)}; }`,
  `.${C.COLUMN_ROW} { display: flex; align-items: center; gap: ${px(M.GAP_XS)}; border-radius: ${px(M.RADIUS)}; border: ${px(M.BORDER_W)} solid transparent; }`,
  `.${C.COLUMN_ROW}:hover { background: ${v(T.HOVER_BG)}; }`,
  `.${C.COLUMN_ROW}.${C.LIST_ITEM_ACTIVE} { background: ${v(T.SELECTION_BG)}; border-color: ${v(T.FOCUS)}; }`,
  `.${C.COLUMN_SELECT} { flex: 1; min-width: 0; display: flex; align-items: center; gap: ${px(M.GAP_SM)}; padding: ${px(M.GAP_XS)} ${px(M.GAP_SM)}; border: 0; background: transparent; color: ${v(T.FG)}; font: inherit; text-align: left; cursor: pointer; }`,
  `.${C.COLUMN_SELECT}:focus-visible { outline: ${px(M.BORDER_W)} solid ${v(T.FOCUS)}; outline-offset: -${px(M.BORDER_W)}; }`,
  `.${C.COLUMN_PK} { flex: none; width: ${px(M.ICON_SIZE)}; font-size: ${px(M.ICON_SIZE)}; color: ${v(T.PK_ICON)}; }`,
  `.${C.COLUMN_NAME} { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }`,
  `.${C.COLUMN_TYPE} { flex: none; font-family: ${v(T.FONT_CODE)}; font-size: ${px(M.FONT_SM)}; color: ${v(T.FG_MUTED)}; }`,
  `.${C.SUMMARY} { font-family: ${v(T.FONT_CODE)}; font-size: ${px(M.FONT_SM)}; color: ${v(T.FG_MUTED)}; word-break: break-word; }`,
];

export const INSPECTOR_STYLESHEET: string = INSPECTOR_RULES.join('\n');
