import { vi } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, type DocumentSnapshot } from '../../shared/protocol.js';
import { CLS, DATA, EVENT, POINTER_BUTTON } from '../constants.js';
import { DiagramApp } from '../main.js';
import type { WorldPoint } from '../scene-types.js';
import { fakeRoot, type FakeElement } from './fakeDom.js';
import { fakeParser } from './fakeParser.js';

export type Msg = { command: string; [k: string]: any };

export const HARNESS_SOURCE = 'Table a {}\nTable b {}\nEnum st {}\nRef: a.id > b.id';

/** Monta um `DiagramApp` com DOM e parser de mentira e devolve atalhos para gestos e mensagens. */
export function setupApp(source = HARNESS_SOURCE, options: { layout?: unknown; parser?: unknown } = {}) {
  const snapshot: DocumentSnapshot = { documentId: 'file:///a.dbml', version: 3, saved: true, title: 'a.dbml', source, layout: options.layout ?? null };
  const root = fakeRoot(1000, 600);
  const listeners = new Map<string, Array<(ev: any) => void>>();
  const win = {
    addEventListener: (type: string, cb: (ev: any) => void) => listeners.set(type, [...(listeners.get(type) ?? []), cb]),
  };
  const host = { postMessage: vi.fn() };
  const { parser: fake, detailCalls, clipboardCalls } = fakeParser();
  // Parser real (Wasm) opcional: os testes de grupos recolhidos precisam da cena do núcleo.
  const parser = options.parser ?? fake;
  const app = new DiagramApp(root as never, host, win as never, parser as never);
  const emit = (type: string, ev: unknown) => (listeners.get(type) ?? []).forEach((l) => l(ev));
  app.start();
  const dispatch = (data: unknown) => emit('message', { data });
  dispatch({ type: DIAGRAM_EVENT.INIT, ...snapshot });

  const svg = () => root.children[0];
  const card = (name: string): FakeElement => svg().byClass(CLS.CARD).find((c) => c.attrs[DATA.NAME] === name)!;
  const sent = (command: string): Msg[] => host.postMessage.mock.calls.map((c) => c[0] as Msg).filter((m) => m.command === command);
  const lastSelection = () => sent(DIAGRAM_COMMAND.SELECTION_CHANGED).at(-1)?.selection;
  /** Câmera atual lida do `transform` do grupo raiz: mundo -> tela. */
  const toScreen = (p: WorldPoint): { clientX: number; clientY: number } => {
    const m = /translate\(([-\d.e]+)px, ([-\d.e]+)px\) scale\(([-\d.e]+)\)/.exec(svg().byClass(CLS.WORLD)[0].style.transform)!;
    const [panX, panY, zoom] = [Number(m[1]), Number(m[2]), Number(m[3])];
    return { clientX: p.x * zoom + panX, clientY: p.y * zoom + panY };
  };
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
  const ack = () => {
    const patch = sent(DIAGRAM_COMMAND.APPLY_PATCH).at(-1)!;
    dispatch({ type: DIAGRAM_EVENT.RESULT, id: patch.id, version: patch.base_version + 1 });
    return patch;
  };
  /** Evento `copy`/`cut`/`paste` do DOM; devolve o que o app fez com a área de transferência. */
  const clip = (type: 'copy' | 'cut' | 'paste', opts: { data?: string; target?: unknown; noClipboardData?: boolean } = {}) => {
    const written: Record<string, string> = {};
    const state = { defaultPrevented: false };
    emit(type, {
      type,
      target: opts.target ?? root,
      clipboardData: opts.noClipboardData
        ? null
        : { getData: () => opts.data ?? '', setData: (mime: string, text: string) => void (written[mime] = text) },
      preventDefault: () => (state.defaultPrevented = true),
    });
    return { written, ...state };
  };
  return { app, root, host, dispatch, emit, svg, card, sent, lastSelection, toScreen, ptr, click, key, ack, clip, detailCalls, clipboardCalls };
}
