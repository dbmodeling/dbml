/**
 * Ponte de tema (design D4): cada papel visual `--dbm-*` aponta para uma variável `--vscode-*`.
 * O VS Code atualiza as `--vscode-*` ao trocar de tema, então tudo aqui é CSS puro e muda ao vivo.
 * Nenhuma cor literal: as faixas de cabeçalho vêm de `table_colors` (wasm) ou do `headercolor` do DBML.
 */
import { ATTR_CLASS, BODY_CLASS, STYLE_TAG } from './constants.js';

/** Papéis visuais. Os nomes são contrato com o SceneRenderer e os próximos tickets: não renomear. */
export const THEME_TOKEN = {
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
  FONT_SIZE_UI: '--dbm-font-size-ui',
  FONT_CODE: '--dbm-font-code',
  WIDGET_BG: '--dbm-widget-bg',
  WIDGET_SHADOW: '--dbm-widget-shadow',
  INPUT_BG: '--dbm-input-bg',
  INPUT_FG: '--dbm-input-fg',
  INPUT_BORDER: '--dbm-input-border',
  BUTTON_BG: '--dbm-button-bg',
  BUTTON_FG: '--dbm-button-fg',
  BUTTON_HOVER_BG: '--dbm-button-hover-bg',
  HOVER_BG: '--dbm-hover-bg',
  TOOLBAR_HOVER: '--dbm-toolbar-hover',
  PK_ICON: '--dbm-pk-icon',
} as const;
export type ThemeToken = (typeof THEME_TOKEN)[keyof typeof THEME_TOKEN];

const VSCODE_VAR_PREFIX = '--vscode-';

/** `var(--vscode-<name>)` com fallback opcional (já em CSS). */
function vscodeVar(name: string, fallback?: string): string {
  return fallback === undefined ? `var(${VSCODE_VAR_PREFIX}${name})` : `var(${VSCODE_VAR_PREFIX}${name}, ${fallback})`;
}

/** Papel visual -> valor CSS (referência a variável do VS Code). */
export const THEME_TOKEN_MAP: Readonly<Record<ThemeToken, string>> = {
  [THEME_TOKEN.CANVAS_BG]: vscodeVar('editor-background'),
  [THEME_TOKEN.GRID]: vscodeVar('editorIndentGuide-background'),
  [THEME_TOKEN.CARD_BG]: vscodeVar('editorWidget-background'),
  [THEME_TOKEN.CARD_BORDER]: vscodeVar('widget-border', vscodeVar('panel-border')),
  [THEME_TOKEN.FG]: vscodeVar('foreground'),
  [THEME_TOKEN.FG_MUTED]: vscodeVar('descriptionForeground'),
  [THEME_TOKEN.FOCUS]: vscodeVar('focusBorder'),
  [THEME_TOKEN.SELECTION_BG]: vscodeVar('list-activeSelectionBackground'),
  [THEME_TOKEN.EDGE]: vscodeVar('editorLineNumber-foreground'),
  [THEME_TOKEN.ERROR]: vscodeVar('errorForeground'),
  [THEME_TOKEN.FONT_UI]: vscodeVar('font-family'),
  [THEME_TOKEN.FONT_SIZE_UI]: vscodeVar('font-size'),
  [THEME_TOKEN.FONT_CODE]: vscodeVar('editor-font-family'),
  [THEME_TOKEN.WIDGET_BG]: vscodeVar('editorWidget-background'),
  [THEME_TOKEN.WIDGET_SHADOW]: vscodeVar('widget-shadow'),
  [THEME_TOKEN.INPUT_BG]: vscodeVar('input-background'),
  [THEME_TOKEN.INPUT_FG]: vscodeVar('input-foreground'),
  [THEME_TOKEN.INPUT_BORDER]: vscodeVar('input-border', 'transparent'),
  [THEME_TOKEN.BUTTON_BG]: vscodeVar('button-background'),
  [THEME_TOKEN.BUTTON_FG]: vscodeVar('button-foreground'),
  [THEME_TOKEN.BUTTON_HOVER_BG]: vscodeVar('button-hoverBackground'),
  [THEME_TOKEN.HOVER_BG]: vscodeVar('list-hoverBackground'),
  [THEME_TOKEN.TOOLBAR_HOVER]: vscodeVar('toolbar-hoverBackground'),
  [THEME_TOKEN.PK_ICON]: vscodeVar('charts-orange', vscodeVar('symbolIcon-keyForeground', vscodeVar('foreground'))),
};

/** Em alto contraste (escuro e claro) bordas e foco passam a usar as variáveis de contraste. */
export const HIGH_CONTRAST_OVERRIDES: Readonly<Partial<Record<ThemeToken, string>>> = {
  [THEME_TOKEN.CARD_BORDER]: vscodeVar('contrastBorder', THEME_TOKEN_MAP[THEME_TOKEN.CARD_BORDER]),
  [THEME_TOKEN.INPUT_BORDER]: vscodeVar('contrastBorder', THEME_TOKEN_MAP[THEME_TOKEN.INPUT_BORDER]),
  [THEME_TOKEN.FOCUS]: vscodeVar('contrastActiveBorder', THEME_TOKEN_MAP[THEME_TOKEN.FOCUS]),
};

const HIGH_CONTRAST_SELECTOR = `body.${BODY_CLASS.HIGH_CONTRAST}, body.${BODY_CLASS.HIGH_CONTRAST_LIGHT}`;

function declarations(tokens: Readonly<Partial<Record<ThemeToken, string>>>): string {
  return Object.entries(tokens)
    .map(([token, value]) => `${token}: ${value};`)
    .join(' ');
}

/** CSS completo da ponte: `:root` com todos os papéis e a sobrescrita de alto contraste. */
export function buildThemeCss(): string {
  return `:root { ${declarations(THEME_TOKEN_MAP)} } ${HIGH_CONTRAST_SELECTOR} { ${declarations(HIGH_CONTRAST_OVERRIDES)} }`;
}

/** Subconjunto do `Document` que a instalação usa (facilita testar sem DOM). */
export interface ThemeDocument {
  adoptedStyleSheets?: CSSStyleSheet[];
  createElement(tag: string): { textContent: string | null };
  head: { append(node: never): void };
}

/**
 * Instala os tokens como folha construída (CSSOM): não depende de `style-src 'unsafe-inline'`
 * nem de nonce de estilo. Sem suporte, cai num `<style>` (a CSP do webview permite estilo inline).
 */
export function installThemeTokens(doc: ThemeDocument): void {
  const css = buildThemeCss();
  if (typeof CSSStyleSheet === 'function' && doc.adoptedStyleSheets) {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(css);
    doc.adoptedStyleSheets = [...doc.adoptedStyleSheets, sheet];
    return;
  }
  const style = doc.createElement(STYLE_TAG);
  style.textContent = css;
  doc.head.append(style as never);
}

export const THEME_KIND = {
  LIGHT: 'light',
  DARK: 'dark',
  HIGH_CONTRAST: 'high-contrast',
  HIGH_CONTRAST_LIGHT: 'high-contrast-light',
} as const;
export type ThemeKind = (typeof THEME_KIND)[keyof typeof THEME_KIND];

type ClassHost = { classList: { contains(token: string): boolean } };

/** Tipo do tema ativo, lido da classe do `<body>`. Sem classe conhecida assume escuro. */
export function currentThemeKind(body: ClassHost = document.body): ThemeKind {
  if (body.classList.contains(BODY_CLASS.HIGH_CONTRAST_LIGHT)) return THEME_KIND.HIGH_CONTRAST_LIGHT;
  if (body.classList.contains(BODY_CLASS.HIGH_CONTRAST)) return THEME_KIND.HIGH_CONTRAST;
  if (body.classList.contains(BODY_CLASS.LIGHT)) return THEME_KIND.LIGHT;
  return THEME_KIND.DARK;
}

type ObserverCtor = new (callback: () => void) => Pick<MutationObserver, 'disconnect'> & {
  observe(target: never, options: MutationObserverInit): void;
};

/**
 * Avisa quando o tipo de tema muda (para o que CSS não resolve, como cores calculadas em JS).
 * Devolve a função que para de observar.
 */
export function watchThemeKind(
  body: ClassHost,
  onChange: (kind: ThemeKind) => void,
  Observer: ObserverCtor = MutationObserver as never
): () => void {
  let last = currentThemeKind(body);
  const observer = new Observer(() => {
    const next = currentThemeKind(body);
    if (next === last) return;
    last = next;
    onChange(next);
  });
  observer.observe(body as never, { attributes: true, attributeFilter: [ATTR_CLASS] });
  return () => observer.disconnect();
}
