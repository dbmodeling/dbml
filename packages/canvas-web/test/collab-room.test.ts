// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { COLLAB_CLOSE_CODE } from '../../collab-protocol/src/index';
import { COLLAB_MSG, COLLAB_SHELL_MODE, COLLAB_UI } from '../src/constants';
import { RoomOnlyTransport, isRoomOnlyShell } from '../src/transport';
import { CollabController } from '../src/workbench/collab-controller';
import { diffStyle } from '../src/workbench/collab-style';
import { HistoryStack } from '../src/workbench/document-controller';

const SOURCE_LOCAL = 'Table local {}';
const SOURCE_ROOM = 'Table room {}';

interface FakeClient {
  canEdit: () => boolean;
  isHydrated: () => boolean;
  applyLocalDbmlText: ReturnType<typeof vi.fn>;
  setTableColor: ReturnType<typeof vi.fn>;
  setGroupColor: ReturnType<typeof vi.fn>;
  setGroupCollapsed: ReturnType<typeof vi.fn>;
  setTablePos: ReturnType<typeof vi.fn>;
  dbmlText: { toString: () => string };
  closeInfo: () => { code: number; reason: string } | null;
  destroy: () => void;
  getPeers: () => never[];
  role: string;
  hostConnected: boolean;
}

function fakeClient(over: Partial<FakeClient> = {}): FakeClient {
  return {
    canEdit: () => true,
    isHydrated: () => true,
    applyLocalDbmlText: vi.fn(() => true),
    setTableColor: vi.fn(),
    setGroupColor: vi.fn(),
    setGroupCollapsed: vi.fn(),
    setTablePos: vi.fn(),
    dbmlText: { toString: () => SOURCE_ROOM },
    closeInfo: () => null,
    destroy: () => undefined,
    getPeers: () => [],
    role: 'editor',
    hostConnected: true,
    ...over,
  };
}

function setup(client: FakeClient | null) {
  const toasts: string[] = [];
  const state = { source: SOURCE_LOCAL, hostSource: SOURCE_LOCAL, positions: {}, extraLayout: {}, els: {} as Record<string, HTMLElement> };
  const ctx = {
    state,
    chrome: { toast: (m: string) => toasts.push(m), renderIslands: vi.fn() },
    editor: { syncEditorValue: vi.fn() },
    doc: { reanalyze: vi.fn() },
    render: { renderAll: vi.fn(), scheduleRender: vi.fn() },
  };
  const controller = new CollabController(ctx as never);
  (controller as unknown as { client: FakeClient | null }).client = client;
  return { controller, state, toasts };
}

describe('sala ao vivo no Web: hidratação', () => {
  it('não publica texto local antes de hidratar; publica depois', () => {
    const client = fakeClient({ isHydrated: () => false });
    const { controller } = setup(client);
    controller.notifyLocalSourceChange('x');
    expect(client.applyLocalDbmlText).not.toHaveBeenCalled();
    client.isHydrated = () => true;
    controller.notifyLocalSourceChange('x');
    expect(client.applyLocalDbmlText).toHaveBeenCalledWith('x');
  });

  it('ao hidratar, o conteúdo da sala substitui o local', () => {
    const { controller, state } = setup(fakeClient());
    (controller as unknown as { handleHydrated(): void }).handleHydrated();
    expect(state.source).toBe(SOURCE_ROOM);
    expect(state.hostSource).toBe(SOURCE_ROOM);
  });
});

describe('sala ao vivo no Web: cor, grupo e collapse', () => {
  it('publica mudanças locais de cor/grupo e não reverte cor remota com layout defasado', () => {
    const client = fakeClient();
    const { controller, state } = setup(client);
    controller.notifyLocalLayoutStyle({ tables: {}, colors: { a: '#111111' }, groups: { g: { color: '#222222', collapsed: true } } });
    expect(client.setTableColor).toHaveBeenCalledWith('a', '#111111');
    expect(client.setGroupColor).toHaveBeenCalledWith('g', '#222222');
    expect(client.setGroupCollapsed).toHaveBeenCalledWith('g', true);

    // Remoto troca a cor de `a`; o próximo save local (sem mudança) não publica nada.
    (controller as unknown as { handleRemoteLayout(l: unknown): void }).handleRemoteLayout({
      tables: { a: { x: 1, y: 2 } },
      colors: { a: '#999999' },
      groups: { g: { color: '#222222', collapsed: true } },
    });
    expect(state.extraLayout).toMatchObject({ colors: { a: '#999999' } });
    client.setTableColor.mockClear();
    controller.notifyLocalLayoutStyle({ tables: {}, ...state.extraLayout });
    expect(client.setTableColor).not.toHaveBeenCalled();
  });
});

describe('sala ao vivo no Web: Viewer, fechamento e Seguir', () => {
  it('Viewer: edição é bloqueada com aviso (com intervalo entre avisos)', () => {
    const { controller, toasts } = setup(fakeClient({ canEdit: () => false }));
    expect(controller.blockViewerEdit()).toBe(true);
    expect(controller.blockViewerEdit()).toBe(true);
    expect(toasts).toEqual(['Somente leitura (Viewer)']);
    expect(COLLAB_UI.READ_ONLY_TOAST_INTERVAL_MS).toBeGreaterThan(0);
  });

  it('Editor não é bloqueado e fora de sala nada é bloqueado', () => {
    expect(setup(fakeClient()).controller.blockViewerEdit()).toBe(false);
    expect(setup(null).controller.blockViewerEdit()).toBe(false);
  });

  it.each([
    [COLLAB_CLOSE_CODE.UNAUTHORIZED, COLLAB_MSG.ROOM_UNAUTHORIZED],
    [COLLAB_CLOSE_CODE.ROOM_FULL, COLLAB_MSG.ROOM_FULL],
    [COLLAB_CLOSE_CODE.ROOM_CLOSED, COLLAB_MSG.ROOM_CLOSED],
  ])('fechamento %i avisa a mensagem do código e sai da sala', (code, message) => {
    const { controller, toasts } = setup(fakeClient({ closeInfo: () => ({ code, reason: '' }) }));
    (controller as unknown as { handleTransportState(s: string): void }).handleTransportState('closed');
    expect(toasts).toEqual([message]);
    expect(controller.isActive()).toBe(false);
  });

  it('fechamento sem código (tentativas esgotadas) vira "conexão perdida"', () => {
    const { controller, toasts } = setup(fakeClient());
    (controller as unknown as { handleTransportState(s: string): void }).handleTransportState('closed');
    expect(toasts).toEqual([COLLAB_MSG.CONNECTION_LOST]);
  });
});

describe('desfazer em sala ao vivo', () => {
  function history(inRoom: boolean, viewer = false) {
    const published: Array<[string, number, number]> = [];
    const toasts: string[] = [];
    const state = {
      source: 'novo texto dos peers',
      positions: { a: { x: 10, y: 10 } } as Record<string, { x: number; y: number }>,
      selection: [] as string[],
      selectedEnum: null,
      selectedRef: null,
      edges: {},
      extraLayout: {},
      undoStack: [] as unknown[],
      redoStack: [] as unknown[],
    };
    const doc = { fullReplace: vi.fn(), sendPatch: vi.fn(), reanalyze: vi.fn(), queueSaveLayout: vi.fn() };
    const ctx = {
      state,
      doc,
      editor: { syncEditorValue: vi.fn() },
      render: { glide: (fn: () => void) => fn() },
      collab: {
        isActive: () => inRoom,
        blockViewerEdit: () => {
          if (viewer) toasts.push('blocked');
          return viewer;
        },
        warnTextUndoInRoom: () => toasts.push('text-undo'),
        notifyLocalTablePos: (k: string, x: number, y: number) => published.push([k, x, y]),
      },
    };
    return { stack: new HistoryStack(ctx as never), state, doc, published, toasts };
  }

  it('em sala: não reescreve o texto, avisa e publica as posições restauradas', () => {
    const { stack, state, doc, published, toasts } = history(true);
    state.undoStack.push({
      source: 'texto antigo',
      positions: { a: { x: 50, y: 60 } },
      selection: [],
      selectedEnum: null,
      selectedRef: null,
      edges: {},
      detail: { default: 'full', tables: {} },
    });
    stack.undo();
    expect(state.source).toBe('novo texto dos peers');
    expect(doc.sendPatch).not.toHaveBeenCalled();
    expect(published).toEqual([['a', 50, 60]]);
    expect(toasts).toEqual([]);
  });

  it('em sala: entrada só de texto avisa que desfazer de texto está desabilitado', () => {
    const { stack, state, doc, published, toasts } = history(true);
    state.undoStack.push({ source: 'texto antigo', positions: { a: { x: 10, y: 10 } }, selection: [], selectedEnum: null, selectedRef: null, edges: {}, detail: { default: 'full', tables: {} } });
    stack.undo();
    expect(state.source).toBe('novo texto dos peers');
    expect(doc.sendPatch).not.toHaveBeenCalled();
    expect(published).toEqual([]);
    expect(toasts).toEqual(['text-undo']);
  });

  it('Viewer: undo e redo são bloqueados e não consomem o histórico', () => {
    const { stack, state } = history(true, true);
    state.undoStack.push({ source: 'x', positions: {}, selection: [], selectedEnum: null, selectedRef: null, edges: {}, detail: { default: 'full', tables: {} } });
    stack.undo();
    stack.redo();
    expect(state.undoStack).toHaveLength(1);
  });

  it('fora de sala: o texto continua sendo restaurado', () => {
    const { stack, state, doc } = history(false);
    state.undoStack.push({ source: 'texto antigo', positions: { a: { x: 10, y: 10 } }, selection: [], selectedEnum: null, selectedRef: null, edges: {}, detail: { default: 'full', tables: {} } });
    stack.undo();
    expect(state.source).toBe('texto antigo');
    expect(doc.sendPatch).toHaveBeenCalled();
  });

  it('em sala: desfazer alteração de detail não dispara aviso falso de undo de texto', () => {
    const { stack, state, toasts } = history(true);
    state.undoStack.push({
      source: 'texto antigo',
      positions: { a: { x: 10, y: 10 } },
      selection: [],
      selectedEnum: null,
      selectedRef: null,
      edges: {},
      detail: { default: 'keys_only', tables: { a: 'collapsed' } },
    });
    stack.undo();
    expect(toasts).toEqual([]);
    expect(state.extraLayout.detail).toEqual({ default: 'keys_only', tables: { a: 'collapsed' } });
  });
});

describe('diffStyle', () => {
  it('detecta cor nova, trocada, removida e collapse', () => {
    const changes = diffStyle(
      { colors: { a: '#111111', b: '#222222' }, groups: { g: { color: '#333333' } } },
      { colors: { a: '#444444' }, groups: { g: { color: '#333333', collapsed: true } } },
    );
    expect(changes).toEqual(
      expect.arrayContaining([
        { kind: 'table_color', key: 'a', color: '#444444' },
        { kind: 'table_color', key: 'b', color: null },
        { kind: 'group_collapsed', key: 'g', collapsed: true },
      ]),
    );
    expect(changes).toHaveLength(3);
  });

  it('detecta mudança de detail_default e overrides por tabela', () => {
    const changes = diffStyle(
      { colors: {}, groups: {}, detail: { default: 'keys_only', tables: { a: 'collapsed' } } },
      { colors: {}, groups: {}, detail: { default: 'full', tables: { b: 'keys_only' } } },
    );
    expect(changes).toEqual(
      expect.arrayContaining([
        { kind: 'detail_default', level: null },
        { kind: 'table_detail', key: 'a', level: null },
        { kind: 'table_detail', key: 'b', level: 'keys_only' },
      ]),
    );
    expect(changes).toHaveLength(3);
  });
});

describe('shell servido pelo relay (modo só sala)', () => {
  const doc = (content?: string) => ({
    querySelector: () => (content === undefined ? null : ({ content } as HTMLMetaElement)),
  });

  it('meta dbml-mode=relay ou hash #room= desligam o /ws clássico; shell normal não', () => {
    expect(isRoomOnlyShell(doc(COLLAB_SHELL_MODE.META_RELAY), { hash: '' })).toBe(true);
    expect(isRoomOnlyShell(doc(), { hash: '#room=abc&t=1&k=2' })).toBe(true);
    expect(isRoomOnlyShell(doc(), { hash: '' })).toBe(false);
    expect(isRoomOnlyShell(doc('outro'), { hash: '' })).toBe(false);
  });

  it('RoomOnlyTransport grava como no-op silencioso', async () => {
    const t = new RoomOnlyTransport();
    await expect(t.sendPatch({} as never)).resolves.toBeUndefined();
    await expect(t.saveLayout({ tables: {} })).resolves.toBeUndefined();
    t.close();
  });
});
