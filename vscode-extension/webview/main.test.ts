import { describe, expect, it, vi } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, type DocumentSnapshot } from '../shared/protocol.js';
import { LOADING_TEXT } from './constants.js';
import { DIAGRAM_PHASE, DiagramApp } from './main.js';

type Node = { attrs: Record<string, string>; textContent: string };

/** DOM mínimo: o esqueleto só precisa criar um elemento e trocá-lo na raiz. */
function fakeRoot() {
  return {
    children: [] as Node[],
    ownerDocument: {
      createElement: () => {
        const el: Node & { setAttribute(k: string, v: string): void } = {
          attrs: {},
          textContent: '',
          setAttribute(k, v) {
            this.attrs[k] = v;
          },
        };
        return el;
      },
    },
    replaceChildren(...nodes: Node[]) {
      this.children = nodes;
    },
  };
}

function setup() {
  const root = fakeRoot();
  const calls: string[] = [];
  let listener: (ev: { data: unknown }) => void = () => {};
  const win = {
    addEventListener: (type: string, cb: (ev: { data: unknown }) => void) => {
      calls.push(`listen:${type}`);
      listener = cb;
    },
  };
  const host = { postMessage: vi.fn((m: unknown) => void calls.push(`post:${JSON.stringify(m)}`)) };
  const app = new DiagramApp(root as never, host, win as never);
  return { app, root, host, calls, dispatch: (data: unknown) => listener({ data }) };
}

describe('DiagramApp (esqueleto)', () => {
  it('start() renderiza "Carregando…" e avisa o host com ready, depois de ouvir mensagens', () => {
    const { app, root, host, calls } = setup();
    app.start();

    expect(root.children).toHaveLength(1);
    expect(root.children[0].textContent).toBe(LOADING_TEXT);
    expect(LOADING_TEXT).toBe('Carregando…');
    expect(host.postMessage).toHaveBeenCalledWith({ command: DIAGRAM_COMMAND.READY });
    expect(calls).toEqual(['listen:message', `post:${JSON.stringify({ command: 'ready' })}`]);
    expect(app.phase).toBe(DIAGRAM_PHASE.LOADING);
  });

  it('o placeholder é um status acessível', () => {
    const { app, root } = setup();
    app.start();
    expect(root.children[0].attrs.role).toBe('status');
  });

  const snapshot: DocumentSnapshot = {
    documentId: 'file:///a.dbml',
    version: 3,
    saved: true,
    title: 'a.dbml',
    source: 'Table a {}',
    layout: { positions: {} },
  };

  it('ao receber init guarda o estado do documento e mantém o placeholder', () => {
    const { app, root, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });

    expect(app.phase).toBe(DIAGRAM_PHASE.INITIALIZED);
    expect(app.document).toEqual(snapshot);
    expect(root.children[0].textContent).toBe(LOADING_TEXT);
  });

  it('update e externalChange atualizam o texto guardado; externalChange preserva o layout', () => {
    const { app, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });
    const { layout: _layout, ...rest } = snapshot;
    dispatch({ type: DIAGRAM_EVENT.EXTERNAL_CHANGE, ...rest, version: 4, source: 'Table b {}', saved: false });
    expect(app.document).toMatchObject({ version: 4, source: 'Table b {}', saved: false, layout: snapshot.layout });
    dispatch({ type: DIAGRAM_EVENT.UPDATE, ...snapshot, version: 5, layout: null });
    expect(app.document).toMatchObject({ version: 5, layout: null });
  });

  it('guarda zoom pedido e ação recebida (execução fica para os próximos tickets)', () => {
    const { app, dispatch } = setup();
    app.start();
    dispatch({ type: DIAGRAM_EVENT.SET_ZOOM, value: 'fit' });
    expect(app.requestedZoom).toBe('fit');
    dispatch({ type: DIAGRAM_EVENT.RUN_ACTION, id: 'Relayout' });
    expect(app.pendingActions).toEqual(['Relayout']);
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
});
