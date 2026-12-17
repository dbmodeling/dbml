// @vitest-environment jsdom
/**
 * Abertura da demo (#251) e tela estreita (#252): Legenda e Minimapa fechados por padrão, ajuste à
 * tela ao abrir o exemplo, tabela nova fora dos painéis flutuantes, modo estreito e toque.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { VIEW_DEFAULTS } from '../src/constants';
import type { WasmApi } from '../src/types';
import { fakeWasm, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const PREFS_KEY = 'dbmodeling.prefs';
const WIDE = 1440;

/** Wasm com `n` tabelas lado a lado. */
function tablesWasm(n: number): WasmApi {
  const base = fakeWasm();
  const names = Array.from({ length: n }, (_, i) => `t${i}`);
  const column = { name: 'id', ty: 'int', pk: true, not_null: true, unique: false };
  const positions = Object.fromEntries(names.map((name, i) => [name, { x: i * 300, y: 0 }]));
  const scene = (_src?: string, known: Record<string, { x: number; y: number }> = {}) => {
    const pos = { ...positions, ...known };
    return {
      positions: pos,
      tables: names.map((name) => ({ name, ...pos[name], w: 260, h: 82, tint: null, fk_columns: [] })),
      groups: [],
      edges: [],
    };
  };
  return {
    ...base,
    parse_and_analyze: () => ({
      schema: { tables: names.map((name) => ({ name, columns: [column] })), refs: [], groups: [] },
      diagnostics: [],
      enums: [],
    }),
    compute_scene: vi.fn(scene),
    compute_layout: () => ({ positions }),
  } as unknown as WasmApi;
}

function setWidth(width: number): void {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
}

function rect(x: number, y: number, w: number, h: number): DOMRect {
  return { x, y, left: x, top: y, width: w, height: h, right: x + w, bottom: y + h, toJSON() {} } as DOMRect;
}

beforeEach(() => {
  installDomStubs();
  localStorage.clear();
  setWidth(WIDE);
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('#251: abertura do diagrama', () => {
  it('Legenda começa fechada', async () => {
    const { workbench, root } = mount(undefined, tablesWasm(8));
    const s = partsOf(workbench).state;
    workbench.runAction('OpenSample');
    await frame();
    expect(s.prefs.legend).toBe(false);
    expect(root.querySelector<HTMLElement>('#legend')!.style.display).toBe('none');
  });

  it('Minimapa fica fechado num diagrama pequeno e abre sozinho num grande', async () => {
    const small = mount(undefined, tablesWasm(8));
    small.workbench.runAction('OpenSample');
    await frame();
    expect(small.root.querySelector<HTMLElement>('#minimap')!.style.display).toBe('none');

    const big = mount(undefined, tablesWasm(VIEW_DEFAULTS.MINIMAP_AUTO_MIN_TABLES));
    big.workbench.runAction('OpenSample');
    await frame();
    expect(big.root.querySelector<HTMLElement>('#minimap')!.style.display).toBe('block');
  });

  it('Minimapa aberto pelo usuário fica aberto e a escolha é gravada', async () => {
    const { workbench, root } = mount(undefined, tablesWasm(3));
    workbench.runAction('OpenSample');
    await frame();
    workbench.runAction('ToggleMinimap');
    await frame();
    expect(root.querySelector<HTMLElement>('#minimap')!.style.display).toBe('block');
    expect(JSON.parse(localStorage.getItem(PREFS_KEY)!).minimapOpen).toBe(true);
  });

  it('preferência antiga `minimap: true` (era o padrão) volta ao automático; `false` continua fechado', () => {
    localStorage.setItem(PREFS_KEY, JSON.stringify({ minimap: true }));
    expect(partsOf(mount().workbench).state.prefs.minimapOpen).toBeNull();
    localStorage.setItem(PREFS_KEY, JSON.stringify({ minimap: false }));
    expect(partsOf(mount().workbench).state.prefs.minimapOpen).toBe(false);
  });

  it('abrir o exemplo ajusta à tela mesmo com a câmera de uma sessão anterior', async () => {
    const { workbench } = mount(undefined, tablesWasm(8));
    const parts = partsOf(workbench);
    workbench.runAction('OpenSample');
    await frame();
    parts.state.zoom = 1.09;
    parts.sessions.saveDocSession();
    const fit = vi.spyOn(parts.canvas, 'fit');
    workbench.runAction('OpenSample');
    await frame();
    expect(fit).toHaveBeenCalled();
  });

  it('tabela nova não nasce embaixo da Legenda', async () => {
    const { workbench, root } = mount(undefined, tablesWasm(1));
    const parts = partsOf(workbench);
    const s = parts.state;
    workbench.runAction('OpenSample');
    await frame();
    vi.spyOn(s.els['surface'], 'getBoundingClientRect').mockReturnValue(rect(0, 0, 1200, 700));
    workbench.runAction('ToggleLegend');
    await frame();
    s.zoom = 1;
    s.pan = { x: 0, y: 0 };
    // a Legenda cobre o centro inteiro da vista
    vi.spyOn(root.querySelector<HTMLElement>('#legend')!, 'getBoundingClientRect').mockReturnValue(rect(300, 150, 600, 400));
    s.positions = {};
    s.pendingNew = 't0';
    parts.doc.computeScene();
    const p = s.positions['t0'];
    const overlapsLegend = p.x < 900 && p.x + 260 > 300 && p.y < 550 && p.y + 82 > 150;
    expect(overlapsLegend).toBe(false);
    expect(p.x).toBeGreaterThanOrEqual(0);
    expect(p.x + 260).toBeLessThanOrEqual(1200);
  });
});

describe('#252: tela estreita', () => {
  it('abaixo do limiar: classe estreita, painéis, Legenda e Minimapa fechados', async () => {
    setWidth(500);
    localStorage.setItem(PREFS_KEY, JSON.stringify({ sidebar: true, inspector: true, legend: true, minimapOpen: true }));
    const { workbench, root } = mount(undefined, tablesWasm(20));
    const s = partsOf(workbench).state;
    workbench.runAction('OpenSample');
    await frame();
    expect(root.querySelector('.wb')!.classList.contains(VIEW_DEFAULTS.NARROW_CLASS)).toBe(true);
    expect(s.prefs.sidebar).toBe(false);
    expect(s.prefs.inspector).toBe(false);
    expect(root.querySelector<HTMLElement>('#legend')!.style.display).toBe('none');
    expect(root.querySelector<HTMLElement>('#minimap')!.style.display).toBe('none');
  });

  it('o modo estreito não grava os painéis fechados nas preferências', async () => {
    setWidth(500);
    localStorage.setItem(PREFS_KEY, JSON.stringify({ sidebar: true, inspector: true }));
    const { workbench } = mount(undefined, tablesWasm(2));
    workbench.runAction('ToggleTheme');
    await frame();
    const saved = JSON.parse(localStorage.getItem(PREFS_KEY)!);
    expect(saved.sidebar).toBe(true);
    expect(saved.inspector).toBe(true);
  });

  it('voltar à largura normal restaura os painéis', async () => {
    setWidth(500);
    localStorage.setItem(PREFS_KEY, JSON.stringify({ sidebar: true, inspector: true }));
    const { workbench, root } = mount(undefined, tablesWasm(2));
    const s = partsOf(workbench).state;
    setWidth(WIDE);
    window.dispatchEvent(new Event('resize'));
    await frame();
    expect(root.querySelector('.wb')!.classList.contains(VIEW_DEFAULTS.NARROW_CLASS)).toBe(false);
    expect(s.prefs.sidebar).toBe(true);
    expect(s.prefs.inspector).toBe(true);
  });

  it('o painel lateral aberto no modo estreito fica por cima do diagrama (sem alça de redimensionar)', async () => {
    setWidth(500);
    const { workbench, root } = mount(undefined, tablesWasm(2));
    workbench.runAction('OpenSample');
    await frame();
    workbench.runAction('ToggleSidebar');
    await frame();
    expect(partsOf(workbench).state.prefs.sidebar).toBe(true);
    expect(root.querySelector<HTMLElement>('#sidebar')!.style.display).toBe('flex');
    expect(root.querySelector<HTMLButtonElement>('[data-resize=left]')!.hidden).toBe(true);
  });

  it('rodapé só com o essencial', async () => {
    setWidth(500);
    const { workbench, root } = mount(undefined, tablesWasm(2));
    workbench.runAction('OpenSample');
    await frame();
    const status = root.querySelector<HTMLElement>('#status')!;
    expect(status.querySelector('.hint')).toBeNull();
    expect(status.querySelector('.detail-seg')).toBeNull();
    expect(status.querySelector('.theme')).toBeNull();
    expect(status.querySelector('.cnts')).not.toBeNull();
  });

  it('o rodapé estreito mostra a conexão só com ícone, texto completo no título', async () => {
    setWidth(500);
    const { workbench, root } = mount(undefined, tablesWasm(2));
    const s = partsOf(workbench).state;
    s.connection = 'offline';
    partsOf(workbench).chrome.renderStatus();
    const conn = root.querySelector<HTMLElement>('#status .conn')!;
    expect(conn.textContent!.trim()).toBe('');
    expect(conn.getAttribute('title')).toBeTruthy();
  });

  it('abre ajustado à tela mesmo com a câmera de uma sessão anterior', async () => {
    setWidth(500);
    localStorage.setItem('dbmodeling.session:example.dbml', JSON.stringify({ zoom: 1.09, pan: { x: 3, y: 4 }, savedAt: 1 }));
    const { workbench } = mount(undefined, tablesWasm(8));
    const s = partsOf(workbench).state;
    workbench.runAction('OpenSample');
    expect(s.needsFit).toBe(true);
  });
});

describe('#252: toque no canvas', () => {
  function touch(target: HTMLElement, type: string, id: number, x: number, y: number): void {
    const e = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
    Object.assign(e, { pointerId: id, pointerType: 'touch' });
    target.dispatchEvent(e);
  }

  it('um dedo move a câmera', async () => {
    const { workbench, root } = mount(undefined, tablesWasm(2));
    const s = partsOf(workbench).state;
    workbench.runAction('OpenSample');
    await frame();
    s.pan = { x: 0, y: 0 };
    const surface = root.querySelector<HTMLElement>('#surface')!;
    touch(surface, 'pointerdown', 1, 100, 100);
    touch(surface, 'pointermove', 1, 130, 80);
    touch(surface, 'pointerup', 1, 130, 80);
    expect(s.pan).toEqual({ x: 30, y: -20 });
  });

  it('pinça dá zoom', async () => {
    const { workbench, root } = mount(undefined, tablesWasm(2));
    const s = partsOf(workbench).state;
    workbench.runAction('OpenSample');
    await frame();
    s.zoom = 1;
    s.pan = { x: 0, y: 0 };
    const surface = root.querySelector<HTMLElement>('#surface')!;
    touch(surface, 'pointerdown', 1, 90, 100);
    touch(surface, 'pointerdown', 2, 110, 100);
    touch(surface, 'pointermove', 2, 130, 100);
    expect(s.zoom).toBeGreaterThan(1);
    touch(surface, 'pointerup', 1, 90, 100);
    touch(surface, 'pointerup', 2, 130, 100);
  });
});
