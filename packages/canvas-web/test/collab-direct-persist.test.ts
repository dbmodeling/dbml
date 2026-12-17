// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { COLLAB_DIRECT_ROUTES, COLLAB_HOST_MODE, COLLAB_ROUTES, COLLAB_UI } from '../src/constants';
import type { TextPatch } from '../src/types';
import { fakeTransport, installDomStubs, mount, partsOf } from './helpers/harness';

const ROOM_KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8';
const HOST_TOKEN = 'h'.repeat(32);
const INITIAL = 'Table users { id int }';
const FROM_GUEST = `${INITIAL}\nTable faturas { id int }`;
const FROM_HOST = `${FROM_GUEST}\nTable pedidos { id int }`;
const CONFLICT_MESSAGE = 'Document changed outside this editor; reload or reconcile changes';

class FakeSocket {
  binaryType = '';
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: { code: number; reason?: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  constructor(readonly url: string) {}
  send(): void {}
  close(): void {}
}

/** Transporte que imita o servidor local: o "disco" só muda por patch/salvar e confere a base esperada. */
function diskTransport(initial: string) {
  const base = fakeTransport();
  const disk = { source: initial, writes: 0 };
  return {
    base,
    disk,
    transport: {
      ...base,
      sendPatch: async (patch: TextPatch) => {
        if (patch.expected_source !== disk.source) throw new Error(CONFLICT_MESSAGE);
        disk.source = patch.new_text;
        disk.writes += 1;
      },
      saveDocument: async (expected: string) => {
        if (disk.source !== expected) throw new Error(CONFLICT_MESSAGE);
      },
    },
  };
}

function stubRoomFetch(): void {
  vi.stubGlobal('fetch', async (url: string) => {
    if (url === COLLAB_ROUTES.API_ROOM_STOP) return new Response('{}', { status: 200 });
    if (url === COLLAB_DIRECT_ROUTES.INVITE) {
      return new Response(JSON.stringify({ link: 'x', upgrade_id: 'u', role: 'editor', expires_in_ms: 1 }), { status: 200 });
    }
    return new Response(
      JSON.stringify({ room_id: 'room1', editor_url: '', viewer_url: '', host_token: HOST_TOKEN, key: ROOM_KEY, host_key: ROOM_KEY }),
      { status: 200 },
    );
  });
}

async function startRoom(mode: string) {
  const { transport, disk, base } = diskTransport(INITIAL);
  const { workbench } = mount(transport as never);
  const ctx = partsOf(workbench);
  base.update(INITIAL, undefined, { saved: true, documentId: 'a.dbml', title: 'a.dbml' });
  (ctx.collab as unknown as { hostMode: string }).hostMode = mode;
  await ctx.collab.startRoom();
  return { ctx, disk };
}

const remote = (ctx: ReturnType<typeof partsOf>, text: string): void =>
  (ctx.collab as unknown as { handleRemoteDbml(t: string): void }).handleRemoteDbml(text);

const advance = (ms: number): Promise<void> => vi.advanceTimersByTimeAsync(ms);

describe('sala P2P direta grava o arquivo do anfitrião (#260)', () => {
  beforeEach(() => {
    installDomStubs();
    vi.stubGlobal('WebSocket', FakeSocket);
    localStorage.clear();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'] });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('edição do convidado chega ao disco sem o anfitrião salvar', async () => {
    stubRoomFetch();
    const { ctx, disk } = await startRoom(COLLAB_HOST_MODE.P2P_DIRECT);
    remote(ctx, FROM_GUEST);
    await advance(COLLAB_UI.DIRECT_SAVE_DEBOUNCE_MS + 1);
    expect(disk.source).toBe(FROM_GUEST);
    ctx.collab.leaveRoom();
  });

  it('edição do anfitrião chega ao disco e uma rajada vira uma gravação só', async () => {
    stubRoomFetch();
    const { ctx, disk } = await startRoom(COLLAB_HOST_MODE.P2P_DIRECT);
    remote(ctx, FROM_GUEST);
    await advance(COLLAB_UI.DIRECT_SAVE_DEBOUNCE_MS + 1);
    const writesBefore = disk.writes;
    const state = ctx.state;
    state.source = FROM_HOST;
    ctx.doc.sendPatch({ range: { start: { line: 0, character: 0 }, end: { line: 0, character: 0 } }, byte_start: 0, byte_end: 0, new_text: '', updated_source: FROM_HOST }, FROM_GUEST);
    await advance(COLLAB_UI.DIRECT_SAVE_DEBOUNCE_MS - 1);
    expect(disk.source).toBe(FROM_GUEST);
    await advance(2);
    expect(disk.source).toBe(FROM_HOST);
    expect(disk.writes).toBe(writesBefore + 1);
    ctx.collab.leaveRoom();
  });

  it('Salvar depois de encerrar a sala não acusa conflito', async () => {
    stubRoomFetch();
    const { ctx, disk } = await startRoom(COLLAB_HOST_MODE.P2P_DIRECT);
    remote(ctx, FROM_GUEST);
    // encerra antes do debounce vencer: o fim da sala grava o que faltava
    await ctx.collab.stopRoom();
    expect(disk.source).toBe(FROM_GUEST);
    await expect(ctx.doc.saveDocument()).resolves.toBe(true);
    expect(ctx.state.savedSource).toBe(FROM_GUEST);
  });

  it('sala com servidor não grava pelo navegador: o ator da sala é quem grava', async () => {
    stubRoomFetch();
    const { ctx, disk } = await startRoom(COLLAB_HOST_MODE.LOCAL);
    remote(ctx, FROM_GUEST);
    await advance(COLLAB_UI.DIRECT_SAVE_DEBOUNCE_MS + 1);
    expect(disk.source).toBe(INITIAL);
    ctx.collab.leaveRoom();
  });
});
