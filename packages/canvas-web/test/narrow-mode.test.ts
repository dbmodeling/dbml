// @vitest-environment jsdom
/** #252: modo estreito (tour não abre, toque fora fecha painéis sobrepostos, captura de ponteiro diferida). */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { GUIDE_STORAGE_KEY, TOUCH_GESTURE } from '../src/constants';
import type { WorkbenchState } from '../src/workbench/state';
import { fakeTransport, frame, installDomStubs, mount, partsOf } from './helpers/harness';

function pointerEvent(type: string, init: Partial<PointerEventInit> & { pointerType?: string; pointerId?: number }): Event {
  const ev = new Event(type, { bubbles: true, cancelable: true }) as unknown as PointerEvent;
  Object.defineProperty(ev, 'pointerType', { value: init.pointerType ?? TOUCH_GESTURE.POINTER_TYPE });
  Object.defineProperty(ev, 'pointerId', { value: init.pointerId ?? 1 });
  Object.defineProperty(ev, 'clientX', { value: init.clientX ?? 0 });
  Object.defineProperty(ev, 'clientY', { value: init.clientY ?? 0 });
  return ev;
}

describe('modo estreito e gestos de toque (#252)', () => {
  const origInnerWidth = window.innerWidth;

  beforeEach(() => {
    installDomStubs();
    document.body.innerHTML = '';
    localStorage.clear();
  });

  afterEach(() => {
    Object.defineProperty(window, 'innerWidth', { value: origInnerWidth, configurable: true });
    vi.unstubAllGlobals();
  });

  it('não dispara o tour nem marca onboarding como concluído em tela estreita', async () => {
    Object.defineProperty(window, 'innerWidth', { value: 500, configurable: true });
    const transport = fakeTransport();
    const { root, workbench } = mount(transport, undefined, { autoGuide: true });
    transport.update('Table users { id int }', undefined, { saved: true, documentId: 'doc-narrow' });
    await frame();
    const { s } = partsOf(workbench).guide as unknown as { s: WorkbenchState };
    expect(s.narrow).toBe(true);
    expect(root.querySelector('.tour-card')).toBeNull();
    expect(localStorage.getItem(GUIDE_STORAGE_KEY.ONBOARDING_DONE)).toBeNull();
  });

  it('tocar ou clicar na superfície em modo estreito fecha painéis sobrepostos', async () => {
    Object.defineProperty(window, 'innerWidth', { value: 500, configurable: true });
    const transport = fakeTransport();
    const { root, workbench } = mount(transport);
    transport.update('Table users { id int }', undefined, { saved: true, documentId: 'doc-narrow' });
    await frame();
    const { s } = partsOf(workbench).narrow as unknown as { s: WorkbenchState };
    expect(s.narrow).toBe(true);

    s.prefs.sidebar = true;
    s.editorOpen = true;
    s.prefs.inspector = true;
    const surf = root.querySelector('#surface') as HTMLElement;
    surf.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
    expect(s.prefs.sidebar).toBe(false);
    expect(s.editorOpen).toBe(false);
    expect(s.prefs.inspector).toBe(false);

    // também fecha via pointerdown de toque
    s.prefs.inspector = true;
    surf.dispatchEvent(pointerEvent('pointerdown', { pointerId: 1, clientX: 50, clientY: 50 }));
    expect(s.prefs.inspector).toBe(false);
  });

  it('bindTouch adia setPointerCapture até passar do limiar de arrasto ou tocar com um segundo dedo', async () => {
    Object.defineProperty(window, 'innerWidth', { value: 1200, configurable: true });
    const transport = fakeTransport();
    const { root } = mount(transport);
    transport.update('Table users { id int }', undefined, { saved: true, documentId: 'doc-wide' });
    await frame();

    const surf = root.querySelector('#surface') as HTMLElement;
    const capture = vi.fn();
    surf.setPointerCapture = capture;

    // toque rápido abaixo do limiar: não captura ponteiro
    surf.dispatchEvent(pointerEvent('pointerdown', { pointerId: 1, clientX: 100, clientY: 100 }));
    surf.dispatchEvent(pointerEvent('pointermove', { pointerId: 1, clientX: 102, clientY: 102 }));
    expect(capture).not.toHaveBeenCalled();
    surf.dispatchEvent(pointerEvent('pointerup', { pointerId: 1, clientX: 102, clientY: 102 }));

    // arrasto acima do limiar: captura ponteiro
    surf.dispatchEvent(pointerEvent('pointerdown', { pointerId: 2, clientX: 100, clientY: 100 }));
    surf.dispatchEvent(pointerEvent('pointermove', { pointerId: 2, clientX: 100 + TOUCH_GESTURE.DRAG_THRESHOLD_PX + 2, clientY: 100 }));
    expect(capture).toHaveBeenCalledWith(2);
    surf.dispatchEvent(pointerEvent('pointerup', { pointerId: 2 }));

    // segundo dedo (pinça): captura ambos imediatamente
    capture.mockClear();
    surf.dispatchEvent(pointerEvent('pointerdown', { pointerId: 3, clientX: 100, clientY: 100 }));
    expect(capture).not.toHaveBeenCalled();
    surf.dispatchEvent(pointerEvent('pointerdown', { pointerId: 4, clientX: 140, clientY: 100 }));
    expect(capture).toHaveBeenCalledWith(3);
    expect(capture).toHaveBeenCalledWith(4);
  });
});
