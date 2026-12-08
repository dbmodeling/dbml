import { describe, expect, it, vi } from 'vitest';
import { CLS, EVENT, KEY_SPACE, POINTER_BUTTON, VIEW } from './constants.js';
import { FakeDocument, type FakeElement } from './test/fakeDom.js';
import { Viewport } from './viewport.js';
import { ViewportController } from './viewport-controller.js';

function setup() {
  const doc = new FakeDocument();
  const svg = doc.createElement('svg');
  svg.clientWidth = 1000;
  svg.clientHeight = 600;
  const win = doc.createElement('window');
  const viewport = new Viewport();
  const onChange = vi.fn();
  const controller = new ViewportController(svg as never, win as never, viewport, onChange);
  const ptr = (type: string, extra: Record<string, unknown>) => svg.dispatch(type, { pointerId: 1, button: 0, clientX: 0, clientY: 0, ...extra });
  return { svg, win, viewport, onChange, controller, ptr };
}

const cls = (el: FakeElement) => el.attrs.class ?? '';

describe('ViewportController: roda', () => {
  it('roda comum faz pan e cancela o scroll', () => {
    const { svg, viewport, onChange } = setup();
    const ev = svg.dispatch(EVENT.WHEEL, { deltaX: 5, deltaY: 20, deltaMode: 0 });
    expect(ev.defaultPrevented).toBe(true);
    expect(viewport).toMatchObject({ panX: -5, panY: -20 });
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it('Shift+roda sem deltaX faz pan horizontal', () => {
    const { svg, viewport } = setup();
    svg.dispatch(EVENT.WHEEL, { deltaX: 0, deltaY: 30, shiftKey: true });
    expect(viewport).toMatchObject({ panX: -30, panY: 0 });
  });

  it('Ctrl+roda dá zoom no cursor (ponto sob o mouse não se move)', () => {
    const { svg, viewport } = setup();
    const cursor = { x: 400, y: 250 };
    const before = viewport.screenToWorld(cursor);
    svg.dispatch(EVENT.WHEEL, { deltaX: 0, deltaY: -100, ctrlKey: true, clientX: cursor.x, clientY: cursor.y, deltaMode: 0 });
    expect(viewport.zoom).toBeGreaterThan(1);
    const after = viewport.screenToWorld(cursor);
    expect(after.x).toBeCloseTo(before.x);
    expect(after.y).toBeCloseTo(before.y);
  });

  it('Ctrl+roda para baixo afasta; Meta também conta', () => {
    const { svg, viewport } = setup();
    svg.dispatch(EVENT.WHEEL, { deltaY: 100, metaKey: true, deltaMode: 0 });
    expect(viewport.zoom).toBeLessThan(1);
  });

  it('pinça (delta pequeno) tem ganho maior que a roda do mouse', () => {
    const a = setup();
    const b = setup();
    const delta = VIEW.PINCH_DELTA_THRESHOLD / 10;
    a.svg.dispatch(EVENT.WHEEL, { deltaY: -delta, ctrlKey: true, deltaMode: 0 });
    b.svg.dispatch(EVENT.WHEEL, { deltaY: -VIEW.PINCH_DELTA_THRESHOLD, ctrlKey: true, deltaMode: 0 });
    expect(Math.log(a.viewport.zoom) / delta).toBeGreaterThan(Math.log(b.viewport.zoom) / VIEW.PINCH_DELTA_THRESHOLD);
  });
});

describe('ViewportController: arrastar', () => {
  it('arrastar com o botão do meio faz pan', () => {
    const { viewport, ptr, svg } = setup();
    ptr(EVENT.POINTER_DOWN, { button: POINTER_BUTTON.MIDDLE, clientX: 100, clientY: 100 });
    expect(svg.capturedPointers.has(1)).toBe(true);
    ptr(EVENT.POINTER_MOVE, { clientX: 130, clientY: 90 });
    ptr(EVENT.POINTER_UP, {});
    expect(viewport).toMatchObject({ panX: 30, panY: -10 });
    expect(svg.capturedPointers.has(1)).toBe(false);
  });

  it('botão primário sem Mão/espaço não faz pan (seleção é do ticket 06)', () => {
    const { viewport, ptr, onChange } = setup();
    ptr(EVENT.POINTER_DOWN, { clientX: 100, clientY: 100 });
    ptr(EVENT.POINTER_MOVE, { clientX: 150, clientY: 150 });
    expect(viewport).toMatchObject({ panX: 0, panY: 0 });
    expect(onChange).not.toHaveBeenCalled();
  });

  it('com a ferramenta Mão o botão primário faz pan e o cursor vira "grab"', () => {
    const { controller, viewport, ptr, svg } = setup();
    controller.setHandTool(true);
    expect(cls(svg)).toContain(CLS.SVG_HAND);
    ptr(EVENT.POINTER_DOWN, { clientX: 10, clientY: 10 });
    expect(cls(svg)).toContain(CLS.SVG_PANNING);
    ptr(EVENT.POINTER_MOVE, { clientX: 25, clientY: 40 });
    ptr(EVENT.POINTER_UP, {});
    expect(viewport).toMatchObject({ panX: 15, panY: 30 });
    expect(cls(svg)).not.toContain(CLS.SVG_PANNING);
    controller.setHandTool(false);
    expect(cls(svg)).not.toContain(CLS.SVG_HAND);
  });

  it('segurar espaço habilita a Mão temporariamente', () => {
    const { win, viewport, ptr, svg } = setup();
    const down = win.dispatch(EVENT.KEY_DOWN, { key: KEY_SPACE });
    expect(down.defaultPrevented).toBe(true);
    expect(cls(svg)).toContain(CLS.SVG_HAND);
    ptr(EVENT.POINTER_DOWN, { clientX: 0, clientY: 0 });
    ptr(EVENT.POINTER_MOVE, { clientX: 8, clientY: 8 });
    ptr(EVENT.POINTER_UP, {});
    expect(viewport).toMatchObject({ panX: 8, panY: 8 });
    win.dispatch(EVENT.KEY_UP, { key: KEY_SPACE });
    expect(cls(svg)).not.toContain(CLS.SVG_HAND);
  });

  it('perder o foco solta o espaço', () => {
    const { win, svg } = setup();
    win.dispatch(EVENT.KEY_DOWN, { key: KEY_SPACE });
    win.dispatch(EVENT.BLUR);
    expect(cls(svg)).not.toContain(CLS.SVG_HAND);
  });

  it('espaço digitado em campo de texto não ativa a Mão', () => {
    const { win, svg } = setup();
    win.dispatch(EVENT.KEY_DOWN, { key: KEY_SPACE, target: { tag: 'input', isContentEditable: false, tagName: 'INPUT' } });
    expect(cls(svg)).not.toContain(CLS.SVG_HAND);
  });

  it('mover sem ter começado um arrasto não faz nada', () => {
    const { ptr, viewport } = setup();
    ptr(EVENT.POINTER_MOVE, { clientX: 50, clientY: 50 });
    expect(viewport.panX).toBe(0);
  });
});
