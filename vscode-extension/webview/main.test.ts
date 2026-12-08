import { describe, expect, it, vi } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT } from '../shared/protocol.js';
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

  it('ao receber init guarda o payload e mantém o placeholder', () => {
    const { app, root, dispatch } = setup();
    app.start();
    const payload = { type: DIAGRAM_EVENT.INIT, source: 'Table a {}' };
    dispatch(payload);

    expect(app.phase).toBe(DIAGRAM_PHASE.INITIALIZED);
    expect(app.initPayload).toEqual(payload);
    expect(root.children[0].textContent).toBe(LOADING_TEXT);
  });

  it('ignora mensagens desconhecidas ou malformadas', () => {
    const { app, dispatch } = setup();
    app.start();
    for (const data of [null, undefined, 'init', 42, { type: 'outra' }, {}]) dispatch(data);
    expect(app.phase).toBe(DIAGRAM_PHASE.LOADING);
    expect(app.initPayload).toBeUndefined();
  });
});
