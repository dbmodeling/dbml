import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ACTION_ID, DIAGRAM_COMMAND, DIAGRAM_EVENT, ELEMENT_KIND, type ActionId, type DocumentSnapshot } from '../shared/protocol.js';
import { ACTION_SPECS } from './actions.js';
import { CLS, DATA, EVENT, INTERACTION, KEY, NODE_KIND, POINTER_BUTTON, VIEW } from './constants.js';
import { DiagramApp } from './main.js';
import { fakeRoot, type FakeElement } from './test/fakeDom.js';
import { fakeParser } from './test/fakeParser.js';

const SOURCE = 'Table a {}\nTable b {}\nEnum st {}\nRef: a.id > b.id';
const snapshot: DocumentSnapshot = { documentId: 'file:///a.dbml', version: 3, saved: true, title: 'a.dbml', source: SOURCE, layout: null };
const REF_LABEL = 'a.id → b.id';

type Msg = { command: string; [k: string]: any };

function setup(source = SOURCE) {
  const root = fakeRoot(1000, 600);
  const listeners = new Map<string, Array<(ev: any) => void>>();
  const win = {
    addEventListener: (type: string, cb: (ev: any) => void) => listeners.set(type, [...(listeners.get(type) ?? []), cb]),
  };
  const host = { postMessage: vi.fn() };
  const { parser, routeCalls } = fakeParser();
  const app = new DiagramApp(root as never, host, win as never, parser as never);
  const emit = (type: string, ev: unknown) => (listeners.get(type) ?? []).forEach((l) => l(ev));
  app.start();
  const dispatch = (data: unknown) => emit('message', { data });
  dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot, source });

  const svg = () => root.children[0];
  const toolbar = () => root.children[1];
  const card = (name: string): FakeElement => svg().byClass(CLS.CARD).find((c) => c.attrs[DATA.NAME] === name)!;
  const sent = (command: string): Msg[] => host.postMessage.mock.calls.map((c) => c[0] as Msg).filter((m) => m.command === command);
  const lastSelection = () => sent(DIAGRAM_COMMAND.SELECTION_CHANGED).at(-1)?.selection;
  const ptr = (type: string, target: FakeElement | undefined, extra: Record<string, unknown> = {}) =>
    svg().dispatch(type, { pointerId: 1, button: POINTER_BUTTON.PRIMARY, clientX: 0, clientY: 0, target: target ?? svg(), ...extra });
  const click = (target: FakeElement | undefined, extra: Record<string, unknown> = {}) => {
    ptr(EVENT.POINTER_DOWN, target, extra);
    ptr(EVENT.POINTER_UP, target, extra);
  };
  const key = (k: string, extra: Record<string, unknown> = {}) => {
    const state = { defaultPrevented: false };
    emit(EVENT.KEY_DOWN, { key: k, code: '', target: root, preventDefault: () => (state.defaultPrevented = true), ...extra });
    return state;
  };
  /** Confirma o último apply_patch como o host faria. */
  const ack = () => {
    const patch = sent(DIAGRAM_COMMAND.APPLY_PATCH).at(-1)!;
    dispatch({ type: DIAGRAM_EVENT.RESULT, id: patch.id, version: patch.base_version + 1 });
    return patch;
  };
  return { app, root, host, dispatch, svg, toolbar, card, sent, lastSelection, ptr, click, key, ack, routeCalls };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('seleção', () => {
  it('clicar num cartão seleciona (dbm-selected) e avisa o host', () => {
    const { card, click, lastSelection } = setup();
    click(card('a'));
    expect(card('a').classList.contains(CLS.SELECTED)).toBe(true);
    expect(lastSelection()).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'a' });
  });

  it('enum seleciona como enum', () => {
    const { card, click, lastSelection } = setup();
    click(card('st'));
    expect(lastSelection()).toEqual({ kind: ELEMENT_KIND.ENUM, name: 'st' });
  });

  it('clicar na aresta seleciona a relação pelo rótulo', () => {
    const { svg, ptr, lastSelection } = setup();
    const edge = svg().byClass(CLS.EDGE)[0];
    ptr(EVENT.POINTER_DOWN, edge.children[0]);
    ptr(EVENT.POINTER_UP, edge.children[0]);
    expect(edge.classList.contains(CLS.SELECTED)).toBe(true);
    expect(lastSelection()).toEqual({ kind: ELEMENT_KIND.REF, name: REF_LABEL });
  });

  it('clicar no fundo limpa a seleção e avisa null', () => {
    const { card, click, lastSelection } = setup();
    click(card('a'));
    click(undefined);
    expect(card('a').classList.contains(CLS.SELECTED)).toBe(false);
    expect(lastSelection()).toBeNull();
  });

  it('Esc limpa a seleção', () => {
    const { card, click, key, lastSelection } = setup();
    click(card('a'));
    key(KEY.ESCAPE);
    expect(lastSelection()).toBeNull();
    expect(card('a').classList.contains(CLS.SELECTED)).toBe(false);
  });

  it('Shift+clique soma à seleção e o último vira o principal', () => {
    const { card, click, lastSelection } = setup();
    click(card('a'));
    click(card('b'), { shiftKey: true });
    expect(card('a').classList.contains(CLS.SELECTED)).toBe(true);
    expect(card('b').classList.contains(CLS.SELECTED)).toBe(true);
    expect(lastSelection()).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'b' });
  });

  it('com a Mão ativa o botão primário não seleciona', () => {
    const { app, card, click } = setup();
    app.runAction(ACTION_ID.HAND_TOOL);
    click(card('a'));
    expect(card('a').classList.contains(CLS.SELECTED)).toBe(false);
  });

  it('reveal seleciona e centraliza, sem devolver o eco ao host', () => {
    const { dispatch, card, sent, svg } = setup();
    const before = svg().byClass(CLS.WORLD)[0].style.transform;
    dispatch({ type: DIAGRAM_EVENT.REVEAL, kind: ELEMENT_KIND.TABLE, name: 'b' });
    expect(card('b').classList.contains(CLS.SELECTED)).toBe(true);
    expect(svg().byClass(CLS.WORLD)[0].style.transform).not.toBe(before);
    expect(sent(DIAGRAM_COMMAND.SELECTION_CHANGED)).toHaveLength(0);
  });

  it('reveal de relação aceita o rótulo orders.user_id → users.id (aqui a.id → b.id)', () => {
    const { dispatch, svg } = setup();
    dispatch({ type: DIAGRAM_EVENT.REVEAL, kind: ELEMENT_KIND.REF, name: REF_LABEL });
    expect(svg().byClass(CLS.EDGE)[0].classList.contains(CLS.SELECTED)).toBe(true);
  });

  it('reveal de elemento que não existe é ignorado', () => {
    const { dispatch, svg } = setup();
    dispatch({ type: DIAGRAM_EVENT.REVEAL, kind: ELEMENT_KIND.TABLE, name: 'nao_existe' });
    expect(svg().findAll((e) => e.classList.contains(CLS.SELECTED))).toHaveLength(0);
  });
});

describe('arrastar cartões', () => {
  const drag = (s: ReturnType<typeof setup>, name: string, dx: number, dy: number) => {
    s.ptr(EVENT.POINTER_DOWN, s.card(name), { clientX: 100, clientY: 100 });
    s.ptr(EVENT.POINTER_MOVE, s.card(name), { clientX: 100 + dx, clientY: 100 + dy });
    s.ptr(EVENT.POINTER_UP, s.card(name), { clientX: 100 + dx, clientY: 100 + dy });
  };

  it('arrastar emite só save_layout (com as posições), nunca apply_patch', () => {
    const s = setup();
    const zoom = Number(/scale\(([\d.]+)\)/.exec(s.svg().byClass(CLS.WORLD)[0].style.transform)![1]);
    const before = s.card('a').attrs.transform;
    drag(s, 'a', 50, 20);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);

    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    const saved = s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT);
    expect(saved).toHaveLength(1);
    const tables = saved[0].layout.tables;
    expect(tables.a).toEqual({ x: Math.round(0 + 50 / zoom), y: Math.round(0 + 20 / zoom) });
    expect(tables.b).toBeDefined();
    expect(tables['enum:st']).toBeDefined();
    expect(s.card('a').attrs.transform).not.toBe(before);
  });

  it('durante o arrasto as arestas são re-roteadas com route_edges (sem reparse)', () => {
    const s = setup();
    s.routeCalls.length = 0;
    s.ptr(EVENT.POINTER_DOWN, s.card('a'), { clientX: 0, clientY: 0 });
    s.ptr(EVENT.POINTER_MOVE, s.card('a'), { clientX: 30, clientY: 0 });
    s.ptr(EVENT.POINTER_MOVE, s.card('a'), { clientX: 60, clientY: 0 });
    expect(s.routeCalls).toHaveLength(2);
    expect(s.routeCalls[1].a.x).toBeGreaterThan(s.routeCalls[0].a.x);
  });

  it('clique sem mover não grava nada', () => {
    const s = setup();
    s.click(s.card('a'));
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS * 2);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT)).toHaveLength(0);
  });

  it('movimento abaixo do limiar ainda é clique', () => {
    const s = setup();
    drag(s, 'a', INTERACTION.DRAG_THRESHOLD_PX - 1, 0);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS * 2);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT)).toHaveLength(0);
  });

  it('arrastar um cartão selecionado entre vários move todos', () => {
    const s = setup();
    s.click(s.card('a'));
    s.click(s.card('b'), { shiftKey: true });
    drag(s, 'a', 40, 0);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    const { tables } = s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT)[0].layout;
    expect(tables.b.x).not.toBe(400);
    expect(tables.a.x).toBeGreaterThan(0);
  });
});

describe('ações: cada ActionId, pelo mesmo registro', () => {
  it('toda ação do protocolo tem handler e descrição', () => {
    const { app } = setup();
    for (const id of Object.values(ACTION_ID)) {
      expect(ACTION_SPECS.some((s) => s.id === id)).toBe(true);
      expect(app.runAction(id)).toBe(true);
    }
  });

  it('NewTable gera apply_patch do núcleo e, confirmado, seleciona a tabela criada', () => {
    const s = setup();
    s.app.runAction(ACTION_ID.NEW_TABLE);
    const patch = s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0];
    expect(patch).toMatchObject({ base_version: 3, patch: { new_text: '\nTable new_table_3 {}', expected_source: SOURCE } });
    s.ack();
    expect(s.app.document?.source).toBe(`${SOURCE}\nTable new_table_3 {}`);
    expect(s.card('new_table_3').classList.contains(CLS.SELECTED)).toBe(true);
    expect(s.lastSelection()).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'new_table_3' });
  });

  it('NewEnum gera o patch do enum e seleciona o enum', () => {
    const s = setup();
    s.app.runAction(ACTION_ID.NEW_ENUM);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0].patch.new_text).toBe('\nEnum new_enum_2 {}');
    s.ack();
    expect(s.lastSelection()).toEqual({ kind: ELEMENT_KIND.ENUM, name: 'new_enum_2' });
  });

  it('GroupSelection agrupa as tabelas selecionadas', () => {
    const s = setup();
    s.click(s.card('a'));
    s.click(s.card('b'), { shiftKey: true });
    s.app.runAction(ACTION_ID.GROUP_SELECTION);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0].patch.new_text).toBe('\nTableGroup g { a b }');
  });

  it('GroupSelection sem tabelas selecionadas não faz nada', () => {
    const s = setup();
    s.app.runAction(ACTION_ID.GROUP_SELECTION);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('DeleteSelection exclui tabela, enum e relação selecionados', () => {
    const s = setup();
    s.click(s.card('a'));
    s.app.runAction(ACTION_ID.DELETE_SELECTION);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0].patch.new_text).not.toContain('Table a');
    s.ack();
    expect(s.app.document?.source).not.toContain('Table a');
    expect(s.card('b')).toBeDefined();

    s.click(s.card('st'));
    s.app.runAction(ACTION_ID.DELETE_SELECTION);
    s.ack();
    expect(s.app.document?.source).not.toContain('Enum st');
  });

  it('DeleteSelection de uma aresta manda delete_ref', () => {
    const s = setup();
    s.app.runAction(ACTION_ID.DELETE_SELECTION); // sem seleção: nada
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    s.host.postMessage.mockClear();
    const edge = s.svg().byClass(CLS.EDGE)[0];
    s.ptr(EVENT.POINTER_DOWN, edge.children[0]);
    s.ptr(EVENT.POINTER_UP, edge.children[0]);
    s.app.runAction(ACTION_ID.DELETE_SELECTION);
    expect(s.app.document?.source).toBe(SOURCE);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0].patch.new_text).not.toContain('Ref:');
  });

  it('Relayout só grava o sidecar: nenhum patch no DBML', () => {
    const s = setup();
    s.click(s.card('a'));
    s.ptr(EVENT.POINTER_DOWN, s.card('a'), { clientX: 0, clientY: 0 });
    s.ptr(EVENT.POINTER_MOVE, s.card('a'), { clientX: 200, clientY: 200 });
    s.ptr(EVENT.POINTER_UP, s.card('a'), { clientX: 200, clientY: 200 });
    s.app.runAction(ACTION_ID.RELAYOUT);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    const layout = s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT).at(-1)!.layout;
    expect(layout.tables.a).toEqual({ x: 0, y: 0 });
  });

  it('modo foco esmaece o que está a mais de 1 salto e desliga no terceiro ciclo', () => {
    const s = setup('Table a {}\nTable b {}\nTable c {}\nRef: a.id > b.id\nRef: b.id > c.id');
    s.click(s.card('a'));
    s.app.runAction(ACTION_ID.FOCUS_MODE);
    const dimmed = () => s.svg().byClass(CLS.CARD).filter((c) => c.classList.contains(CLS.DIMMED)).map((c) => c.attrs[DATA.NAME]);
    expect(dimmed()).toEqual(['c']);
    s.app.runAction(ACTION_ID.FOCUS_MODE);
    expect(dimmed()).toEqual([]);
    s.app.runAction(ACTION_ID.FOCUS_MODE);
    expect(dimmed()).toEqual([]);
  });

  it('zoom: aumentar, diminuir e ajustar mexem na câmera e o percentual da barra acompanha', () => {
    const s = setup();
    const transform = () => s.svg().byClass(CLS.WORLD)[0].style.transform;
    const zoomText = () => s.toolbar().byClass(CLS.TOOLBAR_ZOOM)[0].textContent;
    const start = transform();
    s.app.runAction(ACTION_ID.ZOOM_IN);
    const zoomed = transform();
    expect(zoomed).not.toBe(start);
    s.app.runAction(ACTION_ID.ZOOM_OUT);
    expect(transform()).toBe(start);
    s.app.runAction(ACTION_ID.ZOOM_IN);
    s.app.runAction(ACTION_ID.ZOOM_FIT);
    expect(transform()).toBe(start);
    expect(zoomText()).toMatch(/^\d+%$/);
  });

  it('ZoomToSelection enquadra a seleção', () => {
    const s = setup();
    s.click(s.card('b'));
    const before = s.svg().byClass(CLS.WORLD)[0].style.transform;
    s.app.runAction(ACTION_ID.ZOOM_TO_SELECTION);
    expect(s.svg().byClass(CLS.WORLD)[0].style.transform).not.toBe(before);
  });

  it('as ferramentas Selecionar e Mão alternam o aria-pressed na barra', () => {
    const s = setup();
    const btn = (id: ActionId) => s.toolbar().findAll((e) => e.attrs['data-action'] === id)[0];
    expect(btn(ACTION_ID.SELECT_TOOL).attrs['aria-pressed']).toBe('true');
    s.app.runAction(ACTION_ID.HAND_TOOL);
    expect(btn(ACTION_ID.HAND_TOOL).attrs['aria-pressed']).toBe('true');
    expect(btn(ACTION_ID.SELECT_TOOL).attrs['aria-pressed']).toBe('false');
  });
});

describe('barra, atalhos e run_action executam o mesmo caminho', () => {
  const newTablePatches = (s: ReturnType<typeof setup>) => s.sent(DIAGRAM_COMMAND.APPLY_PATCH).map((m) => m.patch.new_text);

  it('botão da barra = run_action = atalho T', () => {
    const viaToolbar = setup();
    viaToolbar.toolbar().findAll((e) => e.attrs['data-action'] === ACTION_ID.NEW_TABLE)[0].dispatch(EVENT.CLICK);
    const viaHost = setup();
    viaHost.dispatch({ type: DIAGRAM_EVENT.RUN_ACTION, id: ACTION_ID.NEW_TABLE });
    const viaKey = setup();
    viaKey.key('t');
    expect(newTablePatches(viaToolbar)).toEqual(['\nTable new_table_3 {}']);
    expect(newTablePatches(viaHost)).toEqual(newTablePatches(viaToolbar));
    expect(newTablePatches(viaKey)).toEqual(newTablePatches(viaToolbar));
  });

  it('todo botão tem aria-label e title; botões com atalho o mostram no tooltip', () => {
    const { toolbar } = setup();
    const buttons = toolbar().findAll((e) => e.tag === 'button');
    expect(buttons.length).toBe(ACTION_SPECS.filter((s) => s.group).length);
    for (const b of buttons) {
      expect(b.attrs['aria-label']).toBeTruthy();
      expect(b.attrs.title).toContain(b.attrs['aria-label']);
    }
    expect(buttons.find((b) => b.attrs['data-action'] === ACTION_ID.NEW_TABLE)!.attrs.title).toBe('Nova tabela (T)');
  });

  it('a barra é um toolbar acessível', () => {
    const { toolbar } = setup();
    expect(toolbar().attrs.role).toBe('toolbar');
    expect(toolbar().attrs['aria-label']).toBeTruthy();
  });
});

describe('teclado', () => {
  it('Delete exclui a seleção', () => {
    const s = setup();
    s.click(s.card('a'));
    s.key(KEY.DELETE);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(1);
  });

  it('F foca na seleção e Shift+1 ajusta', () => {
    const s = setup();
    s.click(s.card('b'));
    const before = s.svg().byClass(CLS.WORLD)[0].style.transform;
    s.key('f');
    const focused = s.svg().byClass(CLS.WORLD)[0].style.transform;
    expect(focused).not.toBe(before);
    s.key('!', { code: KEY.DIGIT_1_CODE, shiftKey: true });
    expect(s.svg().byClass(CLS.WORLD)[0].style.transform).toBe(before);
  });

  it('Ctrl+L refaz o layout e V/H trocam a ferramenta', () => {
    const s = setup();
    s.key('l', { ctrlKey: true });
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT)).toHaveLength(1);
    s.key('h');
    expect(s.toolbar().findAll((e) => e.attrs['data-action'] === ACTION_ID.HAND_TOOL)[0].attrs['aria-pressed']).toBe('true');
    s.key('v');
    expect(s.toolbar().findAll((e) => e.attrs['data-action'] === ACTION_ID.SELECT_TOOL)[0].attrs['aria-pressed']).toBe('true');
  });

  it('Ctrl+K, Ctrl+B, Ctrl+E, Ctrl+T e Ctrl+N não são capturados', () => {
    const s = setup();
    for (const k of ['k', 'b', 'e', 't', 'n']) {
      expect(s.key(k, { ctrlKey: true }).defaultPrevented).toBe(false);
      expect(s.key(k, { metaKey: true }).defaultPrevented).toBe(false);
    }
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('não captura teclas enquanto o usuário digita num campo', () => {
    const s = setup();
    const input = { tagName: 'INPUT' };
    expect(s.key('t', { target: input }).defaultPrevented).toBe(false);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
  });

  it('setas movem o foco e a seleção entre cartões', () => {
    const s = setup();
    s.click(s.card('a'));
    s.key(KEY.ARROW_RIGHT);
    expect(s.lastSelection()).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'b' });
    expect(s.root.ownerDocument.activeElement).toBe(s.card('b'));
    s.key(KEY.ARROW_LEFT);
    expect(s.lastSelection()).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'a' });
    s.key(KEY.ARROW_DOWN); // o enum fica na linha de baixo
    expect(s.lastSelection()).toEqual({ kind: ELEMENT_KIND.ENUM, name: 'st' });
  });
});

describe('edição em fila e publicação ao host', () => {
  it('duas edições seguidas saem em ordem, a segunda sobre o texto confirmado', () => {
    const s = setup();
    s.app.runAction(ACTION_ID.NEW_TABLE);
    s.app.runAction(ACTION_ID.NEW_ENUM);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(1);
    s.ack();
    const second = s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[1];
    expect(second.base_version).toBe(4);
    expect(second.patch.expected_source).toBe(`${SOURCE}\nTable new_table_3 {}`);
  });

  it('result com erro não altera o texto local', () => {
    const s = setup();
    s.app.runAction(ACTION_ID.NEW_TABLE);
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
    s.dispatch({ type: DIAGRAM_EVENT.RESULT, id: s.sent(DIAGRAM_COMMAND.APPLY_PATCH)[0].id, error: 'recusado' });
    expect(s.app.document?.source).toBe(SOURCE);
    spy.mockRestore();
  });

  it('manda outline, diagnostics e status depois do parse, uma vez cada', () => {
    const s = setup();
    const [outline] = s.sent(DIAGRAM_COMMAND.OUTLINE);
    expect(outline.tables.map((t: any) => t.name)).toEqual(['a', 'b']);
    expect(outline.enums.map((e: any) => e.name)).toEqual(['st']);
    expect(outline.refs[0]).toMatchObject({ from: { table: 'a', columns: ['id'] }, to: { table: 'b' }, relation: '>' });
    expect(s.sent(DIAGRAM_COMMAND.DIAGNOSTICS)).toHaveLength(1);
    expect(s.sent(DIAGRAM_COMMAND.STATUS)).toEqual([{ command: DIAGRAM_COMMAND.STATUS, tables: 2, refs: 1, zoom: expect.any(Number) }]);

    s.dispatch({ type: DIAGRAM_EVENT.EXTERNAL_CHANGE, ...snapshot, source: SOURCE });
    expect(s.sent(DIAGRAM_COMMAND.OUTLINE)).toHaveLength(1);
  });

  it('muda o texto: novo outline e diagnósticos do núcleo vão ao host', () => {
    const s = setup();
    s.dispatch({ type: DIAGRAM_EVENT.EXTERNAL_CHANGE, ...snapshot, version: 4, source: `${SOURCE}\nTable c {}\nERRO` });
    expect(s.sent(DIAGRAM_COMMAND.OUTLINE)).toHaveLength(2);
    expect(s.sent(DIAGRAM_COMMAND.DIAGNOSTICS).at(-1)!.diagnostics[0]).toMatchObject({ severity: 'error', message: 'quebrado' });
    expect(s.sent(DIAGRAM_COMMAND.STATUS).at(-1)).toMatchObject({ tables: 3 });
  });

  it('mudança de zoom manda status depois do debounce', () => {
    const s = setup();
    const before = s.sent(DIAGRAM_COMMAND.STATUS).length;
    s.app.runAction(ACTION_ID.ZOOM_IN);
    s.app.runAction(ACTION_ID.ZOOM_IN);
    expect(s.sent(DIAGRAM_COMMAND.STATUS)).toHaveLength(before);
    vi.advanceTimersByTime(INTERACTION.STATUS_DEBOUNCE_MS);
    expect(s.sent(DIAGRAM_COMMAND.STATUS)).toHaveLength(before + 1);
  });

  it('tabela removida do texto sai da seleção e o host recebe null', () => {
    const s = setup();
    s.click(s.card('a'));
    s.dispatch({ type: DIAGRAM_EVENT.EXTERNAL_CHANGE, ...snapshot, version: 4, source: 'Table b {}' });
    expect(s.lastSelection()).toBeNull();
  });
});

describe('kinds de nó', () => {
  it('os valores de NODE_KIND que o webview usa existem no SVG', () => {
    const s = setup();
    const kinds = new Set(s.svg().findAll((e) => e.attrs[DATA.KIND] !== undefined).map((e) => e.attrs[DATA.KIND]));
    expect(kinds).toEqual(new Set([NODE_KIND.TABLE, NODE_KIND.ENUM, NODE_KIND.EDGE]));
  });
});
