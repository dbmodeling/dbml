import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, type DocumentSnapshot } from '../shared/protocol.js';
import { CLS, ERROR_NO_PARSER, EVENT, LOADING_TEXT, SIDECAR, VIEW, WINDOW_RESIZE_EVENT } from './constants.js';
import { DIAGRAM_PHASE, DiagramApp } from './main.js';
import { fakeRoot, type FakeElement } from './test/fakeDom.js';
import { fakeParser } from './test/fakeParser.js';

function setup(opts: { parser?: boolean } = { parser: true }) {
  const root = fakeRoot(1000, 600);
  const calls: string[] = [];
  const listeners = new Map<string, Array<(ev: any) => void>>();
  const win = {
    addEventListener: (type: string, cb: (ev: any) => void) => {
      calls.push(`listen:${type}`);
      listeners.set(type, [...(listeners.get(type) ?? []), cb]);
    },
  };
  const host = { postMessage: vi.fn((m: unknown) => void calls.push(`post:${JSON.stringify(m)}`)) };
  const { parser, sources } = fakeParser();
  const app = new DiagramApp(root as never, host, win as never, opts.parser === false ? undefined : (parser as never));
  const emit = (type: string, ev: unknown) => (listeners.get(type) ?? []).forEach((l) => l(ev));
  return { app, root, host, calls, sources, emit, dispatch: (data: unknown) => emit('message', { data }) };
}

const snapshot: DocumentSnapshot = {
  documentId: 'file:///a.dbml',
  version: 3,
  saved: true,
  title: 'a.dbml',
  source: 'Table a {}\nTable b {}',
  layout: null,
};

/** Mensagens que o webview mandou ao host com o `command` dado. */
const sentOf = (host: { postMessage: { mock: { calls: unknown[][] } } }, command: string) =>
  host.postMessage.mock.calls.map((c) => c[0] as { command: string }).filter((m) => m.command === command);

const svgOf = (root: FakeElement) => root.children[0];
const world = (root: FakeElement) => svgOf(root).byClass(CLS.WORLD)[0];
const cards = (root: FakeElement) => svgOf(root).byClass(CLS.CARD);

describe('DiagramApp: protocolo', () => {
  it('start() renderiza "Carregando…" e avisa o host com ready, depois de ouvir mensagens', () => {
    const { app, root, host, calls } = setup();
    app.start();

    expect(root.children).toHaveLength(1);
    expect(root.children[0].textContent).toBe(LOADING_TEXT);
    expect(LOADING_TEXT).toBe('Carregando…');
    expect(host.postMessage).toHaveBeenCalledWith({ command: DIAGRAM_COMMAND.READY });
    const listen = calls.indexOf('listen:message');
    const ready = calls.indexOf(`post:${JSON.stringify({ command: 'ready' })}`);
    expect(listen).toBeGreaterThanOrEqual(0);
    expect(ready).toBeGreaterThan(listen);
    expect(app.phase).toBe(DIAGRAM_PHASE.LOADING);
  });

  it('o placeholder é um status acessível', () => {
    const { app, root } = setup();
    app.start();
    expect(root.children[0].attrs.role).toBe('status');
  });

  it('init malformado (sem documentId) é ignorado', () => {
    const { app, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, source: 'x' });
    expect(app.phase).toBe(DIAGRAM_PHASE.LOADING);
    expect(app.document).toBeUndefined();
  });

  it('ignora mensagens desconhecidas ou malformadas', () => {
    const { app, dispatch } = setup();
    app.start();
    for (const data of [null, undefined, 'init', 42, { type: 'outra' }, {}]) dispatch(data);
    expect(app.phase).toBe(DIAGRAM_PHASE.LOADING);
    expect(app.document).toBeUndefined();
  });

  it('run_action de id desconhecido é ignorado', () => {
    const { app, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.RUN_ACTION, id: 'Inexistente' });
    expect(app.runAction('Inexistente')).toBe(false);
  });
});

describe('DiagramApp: desenho', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('init troca o "Carregando…" pelo diagrama SVG com um cartão por tabela', () => {
    const { app, root, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });

    expect(app.phase).toBe(DIAGRAM_PHASE.INITIALIZED);
    expect(app.document).toEqual(snapshot);
    expect(root.children).toHaveLength(3); // diagrama + barra de ferramentas + camada de presença
    expect(svgOf(root).tag).toBe('svg');
    expect(root.textContent).not.toContain(LOADING_TEXT);
    expect(cards(root).map((c) => c.attrs['data-name'])).toEqual(['a', 'b']);
  });

  it('abrir sem viewport salvo ajusta à tela e não grava nada no sidecar', () => {
    const { app, root, host, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS * 4);
    expect(world(root).style.transform).toMatch(/^translate\(/);
    expect(sentOf(host, DIAGRAM_COMMAND.SAVE_LAYOUT)).toHaveLength(0);
  });

  it('abrir com viewport salvo no sidecar usa o viewport', () => {
    const { app, root, dispatch } = setup();
    app.start();
    dispatch({
      type: DIAGRAM_EVENT.INIT,
      ...snapshot,
      layout: { [SIDECAR.VIEWPORT]: { zoom: 2, pan_x: 7, pan_y: 9 } },
    });
    expect(world(root).style.transform).toBe('translate(7px, 9px) scale(2)');
  });

  it('posições do sidecar posicionam os cartões', () => {
    const { app, root, dispatch } = setup();
    app.start();
    dispatch({
      type: DIAGRAM_EVENT.INIT,
      ...snapshot,
      layout: { tables: { a: { x: 11, y: 22 }, b: { x: 33, y: 44 } } },
    });
    expect(cards(root).map((c) => c.attrs.transform)).toEqual(['translate(11, 22)', 'translate(33, 44)']);
  });

  it('update redesenha com o novo texto e preserva o viewport do usuário', () => {
    const { app, root, dispatch, sources } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot, layout: { [SIDECAR.VIEWPORT]: { zoom: 2, pan_x: 7, pan_y: 9 } } });
    dispatch({ type: DIAGRAM_EVENT.UPDATE, ...snapshot, version: 4, source: 'Table a {}\nTable b {}\nTable c {}', layout: null });
    expect(cards(root)).toHaveLength(3);
    expect(world(root).style.transform).toBe('translate(7px, 9px) scale(2)');
    expect(app.document).toMatchObject({ version: 4, layout: null });
    expect(sources).toHaveLength(2);
  });

  it('externalChange atualiza o texto e preserva o layout anterior', () => {
    const { app, root, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot, layout: { tables: { a: { x: 11, y: 22 }, b: { x: 33, y: 44 } } } });
    const { layout: _layout, ...rest } = snapshot;
    dispatch({ type: DIAGRAM_EVENT.EXTERNAL_CHANGE, ...rest, version: 4, source: 'Table a {}\nTable b {}\nTable c {}', saved: false });
    expect(app.document).toMatchObject({ version: 4, saved: false, layout: { tables: { a: { x: 11, y: 22 }, b: { x: 33, y: 44 } } } });
    expect(cards(root).map((c) => c.attrs.transform).slice(0, 2)).toEqual(['translate(11, 22)', 'translate(33, 44)']);
    expect(cards(root)).toHaveLength(3);
  });

  it('pan do usuário grava o viewport no sidecar depois do debounce, preservando o resto', () => {
    const { app, root, host, dispatch } = setup();
    app.start();
    const layout = { tables: { a: { x: 0, y: 0 }, b: { x: 400, y: 0 } }, colors: { a: '#fff' }, viewport: { zoom: 1, pan_x: 0, pan_y: 0 } };
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot, layout });
    svgOf(root).dispatch(EVENT.WHEEL, { deltaX: -10, deltaY: -20, deltaMode: 0 });
    svgOf(root).dispatch(EVENT.WHEEL, { deltaX: -10, deltaY: -20, deltaMode: 0 });
    expect(sentOf(host, DIAGRAM_COMMAND.SAVE_LAYOUT)).toHaveLength(0);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(sentOf(host, DIAGRAM_COMMAND.SAVE_LAYOUT)).toHaveLength(1);
    expect(host.postMessage).toHaveBeenLastCalledWith({
      command: DIAGRAM_COMMAND.SAVE_LAYOUT,
      layout: { ...layout, viewport: { zoom: 1, pan_x: 20, pan_y: 40 } },
    });
  });

  it('set_zoom: número é fator de escala (1 = 100%) e "fit" ajusta à tela; grava o viewport', () => {
    const { app, root, host, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot, layout: { [SIDECAR.VIEWPORT]: { zoom: 1, pan_x: 0, pan_y: 0 } } });
    dispatch({ type: DIAGRAM_EVENT.SET_ZOOM, value: 2 });
    expect(app.requestedZoom).toBe(2);
    expect(world(root).style.transform).toContain('scale(2)');
    dispatch({ type: DIAGRAM_EVENT.SET_ZOOM, value: 'fit' });
    expect(app.requestedZoom).toBe('fit');
    expect(world(root).style.transform).not.toContain('scale(2)');
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(host.postMessage).toHaveBeenLastCalledWith(expect.objectContaining({ command: DIAGRAM_COMMAND.SAVE_LAYOUT }));
  });

  it('set_zoom antes do primeiro desenho é só guardado', () => {
    const { app, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.SET_ZOOM, value: 'fit' });
    expect(app.requestedZoom).toBe('fit');
  });

  it('redimensionar a janela refaz o culling com o novo tamanho', () => {
    const { app, root, dispatch, emit } = setup();
    app.start();
    dispatch({
      type: DIAGRAM_EVENT.INIT,
      ...snapshot,
      layout: { tables: { a: { x: 0, y: 0 }, b: { x: 3000, y: 0 } }, [SIDECAR.VIEWPORT]: { zoom: 1, pan_x: 0, pan_y: 0 } },
    });
    const hidden = () => cards(root).filter((c) => c.style.display === 'none').length;
    expect(hidden()).toBe(1);
    root.clientWidth = 4000;
    emit(WINDOW_RESIZE_EVENT, {});
    expect(hidden()).toBe(0);
  });

  it('sem o módulo Wasm mostra o erro em vez de quebrar', () => {
    const { app, root, dispatch } = setup({ parser: false });
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });
    expect(root.children[0].textContent).toContain(ERROR_NO_PARSER);
    expect(root.children[0].attrs.role).toBe('alert');
  });
});
