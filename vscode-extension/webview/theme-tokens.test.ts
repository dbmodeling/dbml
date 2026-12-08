import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  THEME_KIND,
  THEME_TOKEN,
  THEME_TOKEN_MAP,
  buildThemeCss,
  currentThemeKind,
  installThemeTokens,
  watchThemeKind,
} from './theme-tokens.js';
import { BODY_CLASS } from './constants.js';

/** Papéis fixos consumidos pelo SceneRenderer (ticket 04) e pelos próximos tickets. */
const REQUIRED_ROLES = [
  '--dbm-canvas-bg',
  '--dbm-grid',
  '--dbm-card-bg',
  '--dbm-card-border',
  '--dbm-fg',
  '--dbm-fg-muted',
  '--dbm-focus',
  '--dbm-selection-bg',
  '--dbm-edge',
  '--dbm-error',
  '--dbm-font-ui',
  '--dbm-font-size-ui',
  '--dbm-font-code',
  '--dbm-widget-bg',
  '--dbm-widget-shadow',
  '--dbm-input-bg',
  '--dbm-input-fg',
  '--dbm-input-border',
  '--dbm-button-bg',
  '--dbm-button-fg',
  '--dbm-button-hover-bg',
  '--dbm-hover-bg',
  '--dbm-toolbar-hover',
  '--dbm-pk-icon',
];

function bodyWith(...classes: string[]) {
  return { classList: { contains: (c: string) => classes.includes(c) } };
}

describe('mapa de tokens', () => {
  it('cobre todos os papéis --dbm-* esperados', () => {
    expect(Object.keys(THEME_TOKEN_MAP).sort()).toEqual([...REQUIRED_ROLES].sort());
    expect(Object.values(THEME_TOKEN).sort()).toEqual([...REQUIRED_ROLES].sort());
  });

  it('todo valor aponta para uma variável --vscode-* (sem cor literal)', () => {
    for (const [role, value] of Object.entries(THEME_TOKEN_MAP)) {
      expect(value, role).toMatch(/var\(--vscode-[A-Za-z-]+/);
    }
  });

  it('mapeia os papéis principais para as variáveis do design D4', () => {
    expect(THEME_TOKEN_MAP[THEME_TOKEN.CANVAS_BG]).toBe('var(--vscode-editor-background)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.GRID]).toBe('var(--vscode-editorIndentGuide-background)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.CARD_BG]).toBe('var(--vscode-editorWidget-background)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.CARD_BORDER]).toBe(
      'var(--vscode-widget-border, var(--vscode-panel-border))'
    );
    expect(THEME_TOKEN_MAP[THEME_TOKEN.FG]).toBe('var(--vscode-foreground)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.FG_MUTED]).toBe('var(--vscode-descriptionForeground)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.FOCUS]).toBe('var(--vscode-focusBorder)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.SELECTION_BG]).toBe('var(--vscode-list-activeSelectionBackground)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.EDGE]).toBe('var(--vscode-editorLineNumber-foreground)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.ERROR]).toBe('var(--vscode-errorForeground)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.FONT_UI]).toBe('var(--vscode-font-family)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.FONT_SIZE_UI]).toBe('var(--vscode-font-size)');
    expect(THEME_TOKEN_MAP[THEME_TOKEN.FONT_CODE]).toBe('var(--vscode-editor-font-family)');
  });
});

describe('buildThemeCss', () => {
  const css = buildThemeCss();

  it('declara todos os papéis em :root', () => {
    const root = /:root\s*\{([^}]*)\}/.exec(css)?.[1] ?? '';
    for (const role of REQUIRED_ROLES) expect(root, role).toContain(`${role}:`);
  });

  it('em alto contraste (escuro e claro) troca bordas e foco por contrastBorder/contrastActiveBorder', () => {
    const hc = /body\.vscode-high-contrast,\s*body\.vscode-high-contrast-light\s*\{([^}]*)\}/.exec(css)?.[1] ?? '';
    expect(hc).toContain('--dbm-card-border: var(--vscode-contrastBorder');
    expect(hc).toContain('--dbm-input-border: var(--vscode-contrastBorder');
    expect(hc).toContain('--dbm-focus: var(--vscode-contrastActiveBorder');
  });

  it('é determinístico', () => {
    expect(buildThemeCss()).toBe(css);
  });
});

describe('currentThemeKind', () => {
  it('lê a classe do <body>', () => {
    expect(currentThemeKind(bodyWith(BODY_CLASS.DARK))).toBe(THEME_KIND.DARK);
    expect(currentThemeKind(bodyWith(BODY_CLASS.LIGHT))).toBe(THEME_KIND.LIGHT);
    expect(currentThemeKind(bodyWith(BODY_CLASS.HIGH_CONTRAST))).toBe(THEME_KIND.HIGH_CONTRAST);
    expect(currentThemeKind(bodyWith(BODY_CLASS.HIGH_CONTRAST_LIGHT))).toBe(THEME_KIND.HIGH_CONTRAST_LIGHT);
  });

  it('alto contraste claro vence mesmo com a classe de alto contraste também presente', () => {
    expect(currentThemeKind(bodyWith(BODY_CLASS.HIGH_CONTRAST, BODY_CLASS.HIGH_CONTRAST_LIGHT))).toBe(
      THEME_KIND.HIGH_CONTRAST_LIGHT
    );
  });

  it('sem classe conhecida assume escuro', () => {
    expect(currentThemeKind(bodyWith())).toBe(THEME_KIND.DARK);
  });
});

describe('watchThemeKind', () => {
  it('avisa só quando o tipo muda e desconecta ao parar', () => {
    const classes = new Set<string>([BODY_CLASS.DARK]);
    const body = { classList: { contains: (c: string) => classes.has(c) } };
    let trigger: () => void = () => {};
    const disconnect = vi.fn();
    const observe = vi.fn();
    class FakeObserver {
      constructor(cb: () => void) {
        trigger = cb;
      }
      observe = observe;
      disconnect = disconnect;
    }
    const seen: string[] = [];
    const stop = watchThemeKind(body, (kind) => seen.push(kind), FakeObserver as never);

    expect(observe).toHaveBeenCalledWith(body, { attributes: true, attributeFilter: ['class'] });
    trigger();
    expect(seen).toEqual([]);
    classes.clear();
    classes.add(BODY_CLASS.HIGH_CONTRAST);
    trigger();
    expect(seen).toEqual([THEME_KIND.HIGH_CONTRAST]);
    trigger();
    expect(seen).toHaveLength(1);
    stop();
    expect(disconnect).toHaveBeenCalled();
  });
});

describe('installThemeTokens', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('sem CSSStyleSheet construível cai num <style> no head', () => {
    const style = { textContent: '' };
    const append = vi.fn();
    installThemeTokens({ createElement: () => style, head: { append } } as never);
    expect(append).toHaveBeenCalledWith(style);
    expect(style.textContent).toBe(buildThemeCss());
  });

  it('com adoptedStyleSheets usa CSSOM (não depende de style-src inline)', () => {
    const replaceSync = vi.fn();
    class FakeSheet {
      replaceSync = replaceSync;
    }
    vi.stubGlobal('CSSStyleSheet', FakeSheet);
    const doc = { adoptedStyleSheets: [] as unknown[], createElement: vi.fn(), head: { append: vi.fn() } };
    installThemeTokens(doc as never);
    expect(replaceSync).toHaveBeenCalledWith(buildThemeCss());
    expect(doc.adoptedStyleSheets).toHaveLength(1);
    expect(doc.createElement).not.toHaveBeenCalled();
  });
});
