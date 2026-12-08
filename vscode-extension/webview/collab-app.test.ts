import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ACTION_ID, DIAGRAM_COMMAND, DIAGRAM_EVENT, type CollabStateBody } from '../shared/protocol.js';
import { CLS, COLLAB_CLS, COLLAB_DRAW, COLLAB_LABEL, EVENT, VIEW } from './constants.js';
import { setupApp } from './test/appHarness.js';

const state = (over: Partial<CollabStateBody> = {}): CollabStateBody => ({
  active: true,
  role: 'editor',
  readOnly: false,
  following: null,
  peers: [],
  ...over,
});

const transformOf = (s: ReturnType<typeof setupApp>) => s.svg().byClass(CLS.WORLD)[0].style.transform;
const layer = (s: ReturnType<typeof setupApp>) => s.root.children.find((c) => c.attrs.class === COLLAB_CLS.LAYER);

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('DiagramApp na sala ao vivo', () => {
  it('Viewer: sem edições nem arrastes (pan/zoom seguem) e selo "Somente leitura (Viewer)"', () => {
    const s = setupApp();
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_STATE, ...state({ role: 'viewer', readOnly: true }) });
    s.app.runAction(ACTION_ID.NEW_TABLE);
    s.app.runAction(ACTION_ID.RELAYOUT);
    const before = s.card('a').attrs.transform;
    s.ptr(EVENT.POINTER_DOWN, s.card('a'), { clientX: 100, clientY: 100 });
    s.ptr(EVENT.POINTER_MOVE, s.card('a'), { clientX: 200, clientY: 160 });
    s.ptr(EVENT.POINTER_UP, s.card('a'), { clientX: 200, clientY: 160 });
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS * 2);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);
    expect(s.card('a').attrs.transform).toBe(before);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT).every((m) => !m.moved?.length)).toBe(true);
    expect(layer(s)?.textContent).toContain(COLLAB_LABEL.READ_ONLY);

    const zoomBefore = transformOf(s);
    s.app.runAction(ACTION_ID.ZOOM_IN);
    expect(transformOf(s)).not.toBe(zoomBefore);
  });

  it('arrastar publica save_layout com as chaves movidas e presença com a tabela arrastada', () => {
    const s = setupApp();
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_STATE, ...state() });
    s.ptr(EVENT.POINTER_DOWN, s.card('a'), { clientX: 100, clientY: 100 });
    s.ptr(EVENT.POINTER_MOVE, s.card('a'), { clientX: 150, clientY: 120 });
    vi.advanceTimersByTime(COLLAB_DRAW.PRESENCE_THROTTLE_MS);
    expect(s.sent(DIAGRAM_COMMAND.PRESENCE).some((m) => m.dragging === 'a')).toBe(true);
    s.ptr(EVENT.POINTER_UP, s.card('a'), { clientX: 150, clientY: 120 });
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT).at(-1)?.moved).toEqual(['a']);
  });

  it('cursor local vai ao host em coordenadas de mundo, com throttle de 50 ms', () => {
    const s = setupApp();
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_STATE, ...state() });
    const target = s.toScreen({ x: 10, y: 20 });
    s.ptr(EVENT.POINTER_MOVE, undefined, target);
    s.ptr(EVENT.POINTER_MOVE, undefined, s.toScreen({ x: 11, y: 21 }));
    s.ptr(EVENT.POINTER_MOVE, undefined, s.toScreen({ x: 12, y: 22 }));
    const first = s.sent(DIAGRAM_COMMAND.PRESENCE);
    expect(first).toHaveLength(1);
    expect(first[0].cursor.x).toBeCloseTo(10);
    expect(first[0].cursor.y).toBeCloseTo(20);
    vi.advanceTimersByTime(COLLAB_DRAW.PRESENCE_THROTTLE_MS);
    const all = s.sent(DIAGRAM_COMMAND.PRESENCE);
    expect(all).toHaveLength(2);
    expect(all[1].cursor.x).toBeCloseTo(12);
  });

  it('fora de sala não manda presença', () => {
    const s = setupApp();
    s.ptr(EVENT.POINTER_MOVE, undefined, { clientX: 5, clientY: 5 });
    vi.advanceTimersByTime(COLLAB_DRAW.PRESENCE_THROTTLE_MS * 2);
    expect(s.sent(DIAGRAM_COMMAND.PRESENCE)).toHaveLength(0);
  });

  it('desenha cursor e halo dos outros; Seguir aplica o viewport do peer e pan/zoom manual sai do modo', () => {
    const s = setupApp();
    const peer = { id: 'p1', name: 'Ana', color: '#00b1ba', role: 'editor' as const, cursor: { x: 0, y: 0 }, selected: 'a', viewport: { pan_x: 33, pan_y: 44, zoom: 1.5 } };
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_STATE, ...state({ peers: [peer], following: 'p1' }) });
    vi.advanceTimersByTime(COLLAB_DRAW.FRAME_FALLBACK_MS * 2);
    expect(transformOf(s)).toBe('translate(33px, 44px) scale(1.5)');
    expect(layer(s)?.byClass(COLLAB_CLS.CURSOR)).toHaveLength(1);
    expect(layer(s)?.byClass(COLLAB_CLS.HALO)).toHaveLength(1);
    expect(layer(s)?.byClass(COLLAB_CLS.HALO)[0].style.borderColor).toBe('#00b1ba');
    expect(s.sent(DIAGRAM_COMMAND.FOLLOW_STOPPED)).toHaveLength(0);

    s.app.runAction(ACTION_ID.ZOOM_IN);
    expect(s.sent(DIAGRAM_COMMAND.FOLLOW_STOPPED)).toHaveLength(1);
  });

  it('collab_layout move o cartão sem gravar layout nem virar edição local', () => {
    const s = setupApp();
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_STATE, ...state() });
    const before = s.card('b').attrs.transform;
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables: { b: { x: 640, y: 480 } } });
    expect(s.card('b').attrs.transform).not.toBe(before);
    expect(s.card('b').attrs.transform).toContain('640');
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS * 2);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT)).toHaveLength(0);
  });

  it('saiu da sala: limpa a presença e destrava', () => {
    const s = setupApp();
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_STATE, ...state({ readOnly: true, role: 'viewer' }) });
    s.dispatch({ type: DIAGRAM_EVENT.COLLAB_STATE, ...state({ active: false, role: null }) });
    expect(layer(s)?.children.length ?? 0).toBe(0);
    s.app.runAction(ACTION_ID.NEW_TABLE);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(1);
  });
});
