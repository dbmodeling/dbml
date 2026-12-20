import { AGENT_CLS as C, AGENT_METRICS as M, AGENT_MESSAGE_CLASS_PREFIX as MSG } from './agent-constants.js';
import { CHAT_ROLE } from '../shared/agent.js';
import { THEME_TOKEN as T } from './theme-tokens.js';

const v = (token: string): string => `var(${token})`;
const px = (n: number): string => `${n}px`;

/** CSS da view do agente: só tokens `--dbm-*` (que apontam para `--vscode-*`). */
export const AGENT_STYLESHEET: string = [
  `.${C.ROOT} { display: flex; flex-direction: column; height: 100%; box-sizing: border-box; padding: ${px(M.PAD)}; gap: ${px(M.GAP)};` +
    ` color: ${v(T.FG)}; font-family: ${v(T.FONT_UI)}; font-size: ${v(T.FONT_SIZE_UI)}; }`,
  `.${C.HEADER} { display: flex; flex-direction: column; gap: ${px(M.GAP_SM)}; }`,
  `.${C.PICKER} { display: flex; gap: ${px(M.GAP_SM)}; }`,
  `.${C.SELECT}, .${C.INPUT} { box-sizing: border-box; padding: ${px(M.GAP_SM)}; border: ${px(M.BORDER_W)} solid ${v(T.INPUT_BORDER)};` +
    ` border-radius: ${px(M.RADIUS)}; background: ${v(T.INPUT_BG)}; color: ${v(T.INPUT_FG)}; font: inherit; }`,
  `.${C.SELECT} { flex: 1; min-width: 0; }`,
  `.${C.INPUT} { width: 100%; resize: vertical; }`,
  `.${C.SELECT}:focus-visible, .${C.INPUT}:focus-visible, .${C.BUTTON}:focus-visible { outline: ${px(M.BORDER_W)} solid ${v(T.FOCUS)}; }`,
  `.${C.BUTTON} { border: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; border-radius: ${px(M.RADIUS)}; padding: ${px(M.GAP_SM)} ${px(M.GAP)};` +
    ` background: transparent; color: ${v(T.FG)}; font: inherit; cursor: pointer; }`,
  `.${C.BUTTON}:hover { background: ${v(T.TOOLBAR_HOVER)}; }`,
  `.${C.BUTTON}:disabled { opacity: 0.5; cursor: default; }`,
  `.${C.BUTTON_PRIMARY} { border-color: transparent; background: ${v(T.BUTTON_BG)}; color: ${v(T.BUTTON_FG)}; }`,
  `.${C.BUTTON_PRIMARY}:hover { background: ${v(T.BUTTON_HOVER_BG)}; }`,
  `.${C.STATUS} { color: ${v(T.FG_MUTED)}; font-size: ${px(M.FONT_SM)}; }`,
  `.${C.BANNER} { padding: ${px(M.PAD)}; border: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; border-radius: ${px(M.RADIUS)}; line-height: 1.4; }`,
  `.${C.BANNER} a { display: block; margin-top: ${px(M.GAP_SM)}; }`,
  `.${C.WARNING} { color: ${v(T.FG_MUTED)}; font-size: ${px(M.FONT_SM)}; }`,
  `.${C.PLAN} { display: flex; flex-direction: column; gap: ${px(M.GAP_SM)}; padding: ${px(M.PAD)}; border: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; border-radius: ${px(M.RADIUS)}; }`,
  `.${C.PLAN_TITLE} { font-weight: 600; text-transform: uppercase; font-size: ${px(M.FONT_SM)}; color: ${v(T.FG_MUTED)}; }`,
  `.${C.TRANSCRIPT} { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: ${px(M.GAP)}; }`,
  `.${C.MESSAGE} { white-space: pre-wrap; word-break: break-word; line-height: 1.4; }`,
  `.${MSG}${CHAT_ROLE.USER} { align-self: flex-end; max-width: 90%; padding: ${px(M.GAP_SM)} ${px(M.GAP)}; border-radius: ${px(M.RADIUS)}; background: ${v(T.SELECTION_BG)}; }`,
  `.${MSG}${CHAT_ROLE.THOUGHT} { color: ${v(T.FG_MUTED)}; font-style: italic; }`,
  `.${MSG}${CHAT_ROLE.TOOL} { color: ${v(T.FG_MUTED)}; font-family: ${v(T.FONT_CODE)}; font-size: ${px(M.FONT_SM)}; }`,
  `.${MSG}${CHAT_ROLE.ERROR} { color: ${v(T.ERROR)}; }`,
  `.${MSG}${CHAT_ROLE.NOTICE} { color: ${v(T.FG_MUTED)}; border-left: ${px(M.BORDER_W * 2)} solid ${v(T.CARD_BORDER)}; padding-left: ${px(M.GAP)}; }`,
  `.${C.TOOL_DIFF} { display: block; color: ${v(T.FG_MUTED)}; }`,
  `.${C.PERMISSION}, .${C.AUTH} { display: flex; flex-direction: column; gap: ${px(M.GAP_SM)}; padding: ${px(M.PAD)}; border: ${px(M.BORDER_W)} solid ${v(T.FOCUS)}; border-radius: ${px(M.RADIUS)}; }`,
  `.${C.PERMISSION_ACTIONS} { display: flex; flex-wrap: wrap; gap: ${px(M.GAP_SM)}; }`,
  `.${C.SUGGESTIONS} { display: flex; flex-direction: column; border: ${px(M.BORDER_W)} solid ${v(T.CARD_BORDER)}; border-radius: ${px(M.RADIUS)}; }`,
  `.${C.SUGGESTION} { display: flex; gap: ${px(M.GAP)}; padding: ${px(M.GAP_SM)} ${px(M.GAP)}; border: 0; background: transparent; color: ${v(T.FG)}; font: inherit; text-align: left; cursor: pointer; }`,
  `.${C.SUGGESTION}:hover { background: ${v(T.HOVER_BG)}; }`,
  `.${C.COMPOSER} { display: flex; flex-direction: column; gap: ${px(M.GAP_SM)}; }`,
  `.${C.ACTIONS} { display: flex; justify-content: flex-end; gap: ${px(M.GAP_SM)}; }`,
].join('\n');
