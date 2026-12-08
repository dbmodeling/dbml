import { describe, expect, it, vi } from 'vitest';
import { DATA, EVENT, INTERACTION, NODE_KIND, POINTER_BUTTON } from './constants.js';
import { InteractionController, type InteractionHost, type NodeMove } from './interaction-controller.js';
import { SelectionController, type SelectedNode } from './selection.js';

/** Elemento mínimo: atributos e pai, o que `hitNode`/`closestAttr` leem. */
class El {
  constructor(
    readonly attrs: Record<string, string> = {},
    readonly parentNode: El | null = null
  ) {}
  getAttribute(name: string): string | null {
    return this.attrs[name] ?? null;
  }
}

const CARD = new El({ [DATA.KIND]: NODE_KIND.TABLE, [DATA.NAME]: 'users' });
const ROW = new El({ [DATA.COLUMN]: 'id' }, CARD);
const PORT = new El({ [DATA.PORT]: '' }, ROW);
const PLUS = new El({ [DATA.ADD_COLUMN]: 'users' }, CARD);
const PLUS_ICON = new El({}, PLUS);
const HEADER = new El({}, CARD);

function setup() {
  const listeners = new Map<string, (e: unknown) => void>();
  const target = {
    addEventListener: (type: string, cb: (e: unknown) => void) => void listeners.set(type, cb),
    classList: { add: vi.fn(), remove: vi.fn() },
    setPointerCapture: vi.fn(),
    releasePointerCapture: vi.fn(),
  };
  const renderer = { toggleClass: vi.fn(), elementFor: vi.fn(() => ({})) };
  const selection = new SelectionController(renderer as never, () => undefined);
  const dragEnds: NodeMove[][] = [];
  const renames: SelectedNode[] = [];
  const host: InteractionHost = {
    zoom: () => 1,
    handActive: () => false,
    position: () => ({ x: 0, y: 0 }),
    onDragMove: vi.fn(),
    onDragEnd: (moves) => void dragEnds.push([...moves]),
    toWorld: (x, y) => ({ x, y }),
    linkTarget: () => undefined,
    onLinkMove: vi.fn(),
    onLink: vi.fn(),
    onMarquee: vi.fn(),
    marqueeHits: () => [],
    clearOverlay: vi.fn(),
    onAddColumn: vi.fn(),
    onRename: (node) => void renames.push(node),
  };
  new InteractionController(target as never, selection, host);
  const fire = (type: string, e: Record<string, unknown>) =>
    listeners.get(type)?.({ pointerId: 1, button: POINTER_BUTTON.PRIMARY, clientX: 0, clientY: 0, shiftKey: false, ...e });
  return { target, host, dragEnds, renames, fire };
}

describe('duplo clique', () => {
  it('no cartão renomeia', () => {
    const { fire, renames } = setup();
    fire(EVENT.DBLCLICK, { target: HEADER });
    expect(renames).toEqual([{ kind: NODE_KIND.TABLE, id: 'users' }]);
  });

  it('no botão "+" (ou no ícone dele) não renomeia', () => {
    const { fire, renames } = setup();
    fire(EVENT.DBLCLICK, { target: PLUS });
    fire(EVENT.DBLCLICK, { target: PLUS_ICON });
    expect(renames).toEqual([]);
  });

  it('na alça de coluna não renomeia', () => {
    const { fire, renames } = setup();
    fire(EVENT.DBLCLICK, { target: PORT });
    expect(renames).toEqual([]);
  });
});

describe('segundo pointerdown durante um gesto ativo', () => {
  it('finaliza o arrasto de cartões anterior (grava o que já moveu) antes de começar o novo', () => {
    const { fire, dragEnds, target } = setup();
    fire(EVENT.POINTER_DOWN, { target: HEADER, pointerId: 1 });
    fire(EVENT.POINTER_MOVE, { pointerId: 1, clientX: INTERACTION.DRAG_THRESHOLD_PX * 4, clientY: 0 });
    fire(EVENT.POINTER_DOWN, { target: HEADER, pointerId: 2 });
    expect(dragEnds).toHaveLength(1);
    expect(target.releasePointerCapture).toHaveBeenCalledWith(1);
    expect(target.setPointerCapture).toHaveBeenLastCalledWith(2);
    // o gesto antigo não responde mais ao ponteiro 1
    fire(EVENT.POINTER_UP, { pointerId: 1 });
    expect(dragEnds).toHaveLength(1);
  });

  it('cancela a relação em curso (limpa o overlay) em vez de deixá-la órfã', () => {
    const { fire, host, target } = setup();
    fire(EVENT.POINTER_DOWN, { target: PORT, pointerId: 1 });
    fire(EVENT.POINTER_DOWN, { target: HEADER, pointerId: 2 });
    expect(host.clearOverlay).toHaveBeenCalled();
    expect(target.releasePointerCapture).toHaveBeenCalledWith(1);
    fire(EVENT.POINTER_UP, { pointerId: 1, target: HEADER });
    expect(host.onLink).not.toHaveBeenCalled();
  });
});
