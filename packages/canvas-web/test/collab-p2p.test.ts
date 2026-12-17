// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import golden from '../../../crates/collab/fixtures/golden-v1.json';
import {
  COLLAB_CAPABILITY,
  COLLAB_FRAME,
  COLLAB_LIMITS,
  COLLAB_RTC,
  CollabCipher,
  HybridCollabTransport,
  buildInviteLink,
  encodeControlFrame,
  openDirectAnswerCode,
  utf8Decode,
  type RtcDataChannelLike,
  type RtcIceCandidateInitLike,
  type RtcPeerConnectionLike,
  type RtcSessionDescriptionLike,
} from '../../collab-protocol/src/index';
import { catalog } from '../src/actions';
import {
  COLLAB_DIRECT_ROUTES,
  COLLAB_HOST_MODE,
  COLLAB_LABEL,
  COLLAB_MSG,
  COLLAB_P2P_SETTINGS,
  COLLAB_PALETTE,
  COLLAB_STORAGE_KEY,
} from '../src/constants';
import { setLanguage, t } from '../src/i18n';
import {
  DIRECT_FAILURE,
  DirectHostApi,
  DirectRoomError,
  directFailureMessage,
  formatStunList,
  normalizeStunServers,
  parseStunList,
  renderQrSvg,
  startDirectGuest,
  transportStatusLabel,
} from '../src/workbench/collab-p2p';
import { CollabController } from '../src/workbench/collab-controller';
import { loadPrefs } from '../src/workbench/prefs-store';

const vec = golden.compact_sdp;
const ROOM_KEY = golden.e2ee.key_b64;
const HOST_KEY = golden.p2p_signature.host_public_key_compressed_b64;

afterEach(() => {
  setLanguage('pt-BR');
  vi.unstubAllGlobals();
  localStorage.clear();
});

describe('lista STUN (collab.p2p.stunServers)', () => {
  it('padrão tem no máximo 2 servidores públicos (Cloudflare e Google)', () => {
    expect(COLLAB_P2P_SETTINGS.STUN_SERVERS_DEFAULT).toEqual([
      'stun:stun.cloudflare.com:3478',
      'stun:stun.l.google.com:19302',
    ]);
    expect(COLLAB_P2P_SETTINGS.STUN_SERVERS_DEFAULT.length).toBeLessThanOrEqual(2);
  });

  it('parseia linhas/vírgulas, descarta inválidos e repetidos e respeita o teto', () => {
    expect(parseStunList('stun:a:1\nhttp://x\n stun:b:2 , stun:a:1;stuns:c:3')).toEqual(['stun:a:1', 'stun:b:2', 'stuns:c:3']);
    expect(parseStunList('stun:')).toEqual([]);
    const many = Array.from({ length: 10 }, (_, i) => `stun:h${i}:1`).join('\n');
    expect(parseStunList(many)).toHaveLength(COLLAB_P2P_SETTINGS.STUN_SERVERS_MAX);
  });

  it('lista vazia desliga o STUN; valor inesperado volta ao padrão', () => {
    expect(normalizeStunServers([])).toEqual([]);
    expect(normalizeStunServers(undefined)).toEqual([...COLLAB_P2P_SETTINGS.STUN_SERVERS_DEFAULT]);
    expect(normalizeStunServers('x')).toEqual([...COLLAB_P2P_SETTINGS.STUN_SERVERS_DEFAULT]);
    expect(parseStunList(formatStunList(['stun:a:1', 'stun:b:2']))).toEqual(['stun:a:1', 'stun:b:2']);
  });

  it('preferências persistidas: padrão true/2 STUN e volta o que foi salvo', () => {
    expect(loadPrefs()).toMatchObject({
      collabP2pAllowAsGuest: true,
      collabStunServers: [...COLLAB_P2P_SETTINGS.STUN_SERVERS_DEFAULT],
    });
    localStorage.setItem('dbmodeling.prefs', JSON.stringify({ collabP2pAllowAsGuest: false, collabStunServers: [] }));
    expect(loadPrefs()).toMatchObject({ collabP2pAllowAsGuest: false, collabStunServers: [] });
  });
});

describe('estado do transporte e QR', () => {
  it('rótulos idênticos aos do contrato de UX', () => {
    expect(t(transportStatusLabel('rtc'))).toBe('Direto (P2P)');
    expect(t(transportStatusLabel('connecting'))).toBe('Conectando direto…');
    expect(t(transportStatusLabel('ws'))).toBe('Via relay');
    expect(COLLAB_LABEL.P2P_IP_NOTICE).toBe('Conexão direta: os participantes veem seu IP.');
  });

  it('gera SVG de QR para um convite direto real e recusa texto acima da capacidade', () => {
    const link = buildInviteLink({
      baseUrl: 'http://127.0.0.1:3000',
      roomId: vec.room_id,
      token: 'a'.repeat(32),
      key: ROOM_KEY,
      hostKey: HOST_KEY,
      offer: vec.offer.sealed_b64,
      offerSig: vec.offer.sig_b64,
    });
    const svg = renderQrSvg(link);
    expect(svg).toContain('<svg');
    expect(renderQrSvg('x'.repeat(5000))).toBeNull();
    expect(renderQrSvg('')).toBeNull();
  });

  it('mensagens de erro da Sala direta batem com o contrato', () => {
    expect(directFailureMessage(DIRECT_FAILURE.USED)).toBe('Convite já usado');
    expect(directFailureMessage(DIRECT_FAILURE.EXPIRED)).toBe('Convite expirado — gere um novo');
    expect(directFailureMessage(DIRECT_FAILURE.INVALID)).toBe('Convite inválido ou adulterado');
    expect(directFailureMessage(DIRECT_FAILURE.LOST)).toBe('Conexão perdida — peça um novo convite');
    expect(directFailureMessage(DIRECT_FAILURE.EXHAUSTED)).toBe('Não foi possível conectar. Gere um convite novo.');
  });
});

describe('palette (ids em constantes, sem atalho, acessíveis por teclado)', () => {
  it('registra os seis comandos "Colaboração: …"', () => {
    const entries = catalog().filter((e) => e.group === COLLAB_PALETTE.GROUP);
    expect(entries.map((e) => e.label)).toEqual([
      'Colaboração: hospedar sala P2P',
      'Colaboração: alternar conexão direta (P2P)',
      'Colaboração: forçar via relay',
      'Colaboração: convidar sem servidor',
      'Colaboração: aceitar resposta de convidado',
      'Colaboração: entrar em sala',
    ]);
    expect(entries.map((e) => e.id)).toEqual([
      'CollabHostP2pRoom',
      'CollabToggleP2p',
      'CollabForceRelay',
      'CollabInviteDirect',
      'CollabAcceptDirectAnswer',
      'CollabJoinRoom',
    ]);
  });

  it('tem tradução em inglês', () => {
    setLanguage('en');
    expect(catalog().find((e) => e.id === 'CollabForceRelay')?.label).toBe('Collaboration: force via relay');
  });
});

describe('DirectHostApi (Sala direta hospedada pelo servidor local)', () => {
  const ok = (body: unknown) => new Response(JSON.stringify(body), { status: 200 });
  const fail = (status: number, code?: string) => new Response(JSON.stringify(code ? { code } : {}), { status });

  it('cria convite e aceita resposta pelos endpoints, com Authorization', async () => {
    const calls: Array<{ url: string; init?: RequestInit }> = [];
    const api = new DirectHostApi(
      () => ({ Authorization: 'Bearer tok' }),
      async (url, init) => {
        calls.push({ url, init });
        return ok({ link: 'http://h#room=r', upgrade_id: 'u', role: 'editor', expires_in_ms: 1 });
      },
    );
    const invite = await api.createInvite('editor');
    expect(invite.link).toBe('http://h#room=r');
    await api.acceptAnswer('  dbml-answer:abc  ');
    expect(calls.map((c) => c.url)).toEqual([COLLAB_DIRECT_ROUTES.INVITE, COLLAB_DIRECT_ROUTES.ACCEPT]);
    expect(JSON.parse(calls[1].init?.body as string)).toEqual({ code: 'dbml-answer:abc' });
    expect((calls[0].init?.headers as Record<string, string>).Authorization).toBe('Bearer tok');
  });

  it.each([
    [409, 'invite_used', DIRECT_FAILURE.USED],
    [410, 'invite_expired', DIRECT_FAILURE.EXPIRED],
    [400, 'invite_invalid', DIRECT_FAILURE.INVALID],
    [404, undefined, DIRECT_FAILURE.UNAVAILABLE],
  ])('HTTP %i (%s) vira %s', async (status, code, failure) => {
    const api = new DirectHostApi(() => ({}), async () => fail(status, code));
    await expect(api.acceptAnswer('x')).rejects.toMatchObject({ failure });
  });

  it('falha de rede vira "indisponível"', async () => {
    const api = new DirectHostApi(() => ({}), async () => {
      throw new Error('offline');
    });
    await expect(api.createInvite('editor')).rejects.toBeInstanceOf(DirectRoomError);
  });
});

// ---- convidado da Sala direta (RTCPeerConnection falso) ----

class FakeChannel implements RtcDataChannelLike {
  readyState = 'open';
  binaryType = 'arraybuffer';
  bufferedAmount = 0;
  bufferedAmountLowThreshold = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onclose: ((ev: unknown) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onbufferedamountlow: ((ev: unknown) => void) | null = null;
  readonly sent: Uint8Array[] = [];
  constructor(readonly label: string) {}
  send(data: Uint8Array | ArrayBuffer): void {
    this.sent.push(data instanceof Uint8Array ? data : new Uint8Array(data));
  }
  close(): void {
    this.readyState = 'closed';
  }
}

class FakePc implements RtcPeerConnectionLike {
  iceConnectionState = 'new';
  onicecandidate: ((ev: { candidate: null | { candidate: string; sdpMid: string | null; sdpMLineIndex: number | null } }) => void) | null = null;
  oniceconnectionstatechange: ((ev: unknown) => void) | null = null;
  ondatachannel: ((ev: { channel: RtcDataChannelLike }) => void) | null = null;
  localDescription: RtcSessionDescriptionLike | null = null;
  remote: RtcSessionDescriptionLike | null = null;
  closed = false;
  createDataChannel(): RtcDataChannelLike {
    throw new Error('convidado direto não cria canais');
  }
  createOffer(): Promise<RtcSessionDescriptionLike> {
    throw new Error('convidado direto não cria offer');
  }
  async createAnswer(): Promise<RtcSessionDescriptionLike> {
    return { type: 'answer', sdp: vec.answer.input_sdp };
  }
  async setLocalDescription(desc: RtcSessionDescriptionLike): Promise<void> {
    this.localDescription = desc;
    queueMicrotask(() => this.onicecandidate?.({ candidate: null }));
  }
  async setRemoteDescription(desc: RtcSessionDescriptionLike): Promise<void> {
    this.remote = desc;
  }
  async addIceCandidate(_c: RtcIceCandidateInitLike | null): Promise<void> {}
  close(): void {
    this.closed = true;
  }
  openChannels(): { sync: FakeChannel; presence: FakeChannel } {
    const sync = new FakeChannel(COLLAB_RTC.CHANNEL_SYNC);
    const presence = new FakeChannel(COLLAB_RTC.CHANNEL_PRESENCE);
    this.ondatachannel?.({ channel: sync });
    this.ondatachannel?.({ channel: presence });
    return { sync, presence };
  }
}

function directInvite(over: Record<string, string | undefined> = {}) {
  return {
    baseUrl: '',
    roomId: vec.room_id,
    token: 'a'.repeat(32),
    key: ROOM_KEY,
    hostKey: HOST_KEY,
    offer: vec.offer.sealed_b64,
    offerSig: vec.offer.sig_b64,
    ...over,
  };
}

describe('convidado da Sala direta no navegador', () => {
  it('valida o convite, devolve o código de resposta e manda o ClientHello como primeiro frame do sync', async () => {
    const pc = new FakePc();
    const { transport, answerCode, upgradeId } = await startDirectGuest({
      invite: directInvite(),
      displayName: 'Ana',
      stunServers: [],
      peerConnectionFactory: () => pc,
    });
    // O offer do convite virou SDP completo (CRLF, setup:actpass) antes da resposta.
    expect(pc.remote?.type).toBe('offer');
    expect(pc.remote?.sdp).toContain('a=setup:actpass\r\n');
    expect(upgradeId).toBe(vec.offer.upgrade_id);
    expect(answerCode.startsWith(COLLAB_RTC.DIRECT_ANSWER_PREFIX)).toBe(true);
    const opened = await openDirectAnswerCode(answerCode, vec.room_id, CollabCipher.fromBase64Url(ROOM_KEY));
    expect(opened.upgradeId).toBe(vec.offer.upgrade_id);
    expect(opened.compact.setup).not.toBe('actpass');

    const states: string[] = [];
    const statuses: string[] = [];
    transport.onStateChange((s) => states.push(s));
    transport.onStatusChange((s) => statuses.push(s));
    expect(transport.getStatus()).toBe('connecting');

    const { sync } = pc.openChannels();
    expect(sync.sent).toHaveLength(1);
    expect(sync.sent[0][0]).toBe(COLLAB_FRAME.CONTROL);
    const hello = JSON.parse(utf8Decode(sync.sent[0].subarray(1)));
    expect(hello).toMatchObject({ type: 'client_hello', display_name: 'Ana', capabilities: [COLLAB_CAPABILITY.P2P_V1] });
    expect(states).toEqual(['connected']);
    expect(statuses).toEqual(['rtc']);
    expect(transport.getStatus()).toBe('rtc');

    // Queda do link: sessão encerra (sem WebSocket de reserva).
    pc.iceConnectionState = 'failed';
    pc.oniceconnectionstatechange?.({});
    expect(states.at(-1)).toBe('closed');
    expect(pc.closed).toBe(true);
  });

  it('ICE "failed" antes da primeira conexão não encerra: o Host pode colar a resposta depois', async () => {
    vi.useFakeTimers();
    try {
      const pc = new FakePc();
      const { transport } = await startDirectGuest({
        invite: directInvite(),
        displayName: 'Ana',
        stunServers: [],
        peerConnectionFactory: () => pc,
        connectDeadlineMs: 60_000,
      });
      const states: string[] = [];
      transport.onStateChange((s) => states.push(s));
      // O navegador desiste das checagens em ~30 s sem resposta (o Host ainda não colou a resposta).
      pc.iceConnectionState = 'failed';
      pc.oniceconnectionstatechange?.({});
      pc.iceConnectionState = 'disconnected';
      pc.oniceconnectionstatechange?.({});
      vi.advanceTimersByTime(30_000);
      expect(states).toEqual([]);
      expect(pc.closed).toBe(false);
      // As checagens do Host chegam e o link abre normalmente.
      pc.iceConnectionState = 'connected';
      pc.oniceconnectionstatechange?.({});
      pc.openChannels();
      expect(states).toEqual(['connected']);
      vi.advanceTimersByTime(120_000);
      expect(states).toEqual(['connected']);
    } finally {
      vi.useRealTimers();
    }
  });

  it('sem abrir até o prazo do convite: encerra com motivo distinto (gere um convite novo)', async () => {
    vi.useFakeTimers();
    try {
      const pc = new FakePc();
      const { transport } = await startDirectGuest({
        invite: directInvite(),
        displayName: 'Ana',
        stunServers: [],
        peerConnectionFactory: () => pc,
        connectDeadlineMs: 60_000,
      });
      pc.iceConnectionState = 'failed';
      pc.oniceconnectionstatechange?.({});
      vi.advanceTimersByTime(59_999);
      expect(transport.closeInfo()).toBeNull();
      vi.advanceTimersByTime(1);
      expect(transport.closeInfo()?.reason).toBe(COLLAB_RTC.REASON_DIRECT_RECONNECT_EXHAUSTED);
      expect(pc.closed).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it.each([
    ['sem #o=', { offer: undefined }],
    ['sem #h=', { hostKey: undefined }],
    ['assinatura trocada', { offerSig: vec.offer.sig_b64.replace(/.$/, (c: string) => (c === 'A' ? 'B' : 'A')) }],
    ['offer adulterado', { offer: vec.offer.sealed_b64.replace(/.$/, (c: string) => (c === 'A' ? 'B' : 'A')) }],
  ])('recusa convite %s antes de criar a conexão', async (_name, over) => {
    const factory = vi.fn(() => new FakePc());
    await expect(
      startDirectGuest({ invite: directInvite(over), displayName: 'x', stunServers: [], peerConnectionFactory: factory }),
    ).rejects.toMatchObject({ failure: DIRECT_FAILURE.INVALID });
    expect(factory).not.toHaveBeenCalled();
  });
});

// ---- controlador: seletor, aviso, status e comandos ----

class FakeSocket {
  static instances: FakeSocket[] = [];
  binaryType = '';
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: { code: number; reason?: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  readonly sent: Uint8Array[] = [];
  constructor(readonly url: string) {
    FakeSocket.instances.push(this);
  }
  send(data: Uint8Array): void {
    this.sent.push(data);
  }
  close(): void {}
  open(): void {
    this.readyState = 1;
    this.onopen?.({});
  }
}

function controllerSetup() {
  const toasts: string[] = [];
  const surface = document.createElement('div');
  const state = {
    source: 'Table t {}',
    hostSource: 'Table t {}',
    positions: {},
    extraLayout: {},
    els: { surface } as Record<string, HTMLElement>,
    prefs: loadPrefs(),
    pan: { x: 0, y: 0 },
    zoom: 1,
    selection: [] as string[],
    drag: null,
  };
  const ctx = {
    state,
    chrome: { toast: (m: string) => toasts.push(m), renderIslands: vi.fn(), renderStatus: vi.fn() },
    editor: { syncEditorValue: vi.fn() },
    doc: { reanalyze: vi.fn() },
    render: { renderAll: vi.fn(), scheduleRender: vi.fn() },
    prefsStore: { savePrefs: vi.fn() },
  };
  const controller = new CollabController(ctx as never);
  type Internals = {
    buildPopoverHtml(): string;
    roomKind: string;
    p2pTransport: unknown;
    client: unknown;
    hostMode: string;
  };
  return { controller, ctx, state, toasts, surface, internals: controller as unknown as Internals };
}

function fakeHybrid(status: 'ws' | 'connecting' | 'rtc') {
  const hybrid = Object.create(HybridCollabTransport.prototype) as HybridCollabTransport;
  Object.assign(hybrid, {
    getStatus: () => status,
    onStatusChange: () => () => undefined,
    setP2pEnabled: vi.fn(),
    forceRelay: vi.fn(),
  });
  return hybrid;
}

const fakeClient = (caps?: string[]) => ({
  role: 'editor',
  getPeers: () => [
    { info: { peer_id: 'p1', display_name: 'Bia', color: '#fff', role: 'editor', capabilities: caps }, lastSeq: 0, lastSeenMs: 0 },
  ],
  destroy: () => undefined,
  canEdit: () => true,
  hasWelcome: () => true,
  isHydrated: () => true,
  closeInfo: () => null,
  hostConnected: true,
});

describe('seletor de hospedagem e aviso inline', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('oferece os 4 modos; os existentes não mostram aviso novo', () => {
    const { internals } = controllerSetup();
    const html = internals.buildPopoverHtml();
    for (const label of [COLLAB_LABEL.MODE_LOCAL, COLLAB_LABEL.MODE_RELAY, COLLAB_LABEL.MODE_P2P_RELAY, COLLAB_LABEL.MODE_P2P_DIRECT]) {
      expect(html).toContain(label);
    }
    expect(html).not.toContain(COLLAB_LABEL.P2P_IP_NOTICE);
    internals.hostMode = COLLAB_HOST_MODE.RELAY;
    expect(internals.buildPopoverHtml()).not.toContain(COLLAB_LABEL.P2P_IP_NOTICE);
  });

  it.each([COLLAB_HOST_MODE.P2P_RELAY, COLLAB_HOST_MODE.P2P_DIRECT])('escolher %s mostra o aviso de IP inline (sem modal)', (mode) => {
    const { controller, internals } = controllerSetup();
    controller.openHostP2pRoom();
    internals.hostMode = mode;
    const html = internals.buildPopoverHtml();
    expect(html).toContain(COLLAB_LABEL.P2P_IP_NOTICE);
    expect(html).toContain('role="note"');
  });

  it('"hospedar sala P2P" escolhe o modo, persiste a escolha e abre o painel sem iniciar a sala', () => {
    const { controller, surface, internals } = controllerSetup();
    controller.openHostP2pRoom();
    expect(internals.hostMode).toBe(COLLAB_HOST_MODE.P2P_RELAY);
    expect(localStorage.getItem(COLLAB_STORAGE_KEY.HOST_MODE)).toBe(COLLAB_HOST_MODE.P2P_RELAY);
    expect(controller.isPopoverOpen()).toBe(true);
    expect(surface.querySelector('#collab-p2p-notice')).not.toBeNull();
  });

  it('sala ativa comum (LAN/relay/túnel) não mostra estado de transporte nem aviso', () => {
    const { controller, internals } = controllerSetup();
    internals.client = fakeClient([COLLAB_CAPABILITY.P2P_V1]);
    const html = internals.buildPopoverHtml();
    expect(html).not.toContain(COLLAB_LABEL.P2P_IP_NOTICE);
    expect(html).not.toContain('collab-transport');
    expect(html).not.toContain('collab-peer-link');
    expect(controller.transportStatus()).toBeNull();
    expect(controller.transportStatusText()).toBeNull();
  });
});

describe('Sala P2P ativa: estado, link por participante e "Forçar via relay"', () => {
  it.each([
    ['rtc', 'Direto (P2P)', true],
    ['connecting', 'Conectando direto…', true],
    ['ws', 'Via relay', false],
  ] as const)('status %s mostra "%s"', (status, text, force) => {
    const { controller, internals } = controllerSetup();
    internals.client = fakeClient([COLLAB_CAPABILITY.P2P_V1]);
    internals.roomKind = 'p2p';
    internals.p2pTransport = fakeHybrid(status);
    const html = internals.buildPopoverHtml();
    expect(html).toContain(text);
    expect(html).toContain(COLLAB_LABEL.P2P_IP_NOTICE);
    expect(html).toContain('collab-peer-link');
    expect(html.includes('data-collab-act="force-relay"')).toBe(force);
    expect(controller.transportStatusText()).toBe(text);
  });

  it('participante sem p2p-v1 não ganha ícone de link direto', () => {
    const { internals } = controllerSetup();
    internals.client = fakeClient(undefined);
    internals.roomKind = 'p2p';
    internals.p2pTransport = fakeHybrid('rtc');
    expect(internals.buildPopoverHtml()).not.toContain('collab-peer-link');
  });

  it('"forçar via relay" fecha o link direto; sem link avisa', () => {
    const { controller, internals, toasts } = controllerSetup();
    const hybrid = fakeHybrid('rtc');
    internals.client = fakeClient();
    internals.p2pTransport = hybrid;
    controller.forceRelay();
    expect(hybrid.forceRelay).toHaveBeenCalledOnce();
    expect(toasts.at(-1)).toBe(COLLAB_MSG.P2P_FORCED_RELAY);
    internals.p2pTransport = null;
    controller.forceRelay();
    expect(toasts.at(-1)).toBe(COLLAB_MSG.P2P_NOT_ACTIVE);
  });

  it('"alternar conexão direta" persiste collab.p2p.allowAsGuest e aplica ao link em curso', () => {
    const { controller, internals, ctx, state, toasts } = controllerSetup();
    const hybrid = fakeHybrid('rtc');
    internals.client = fakeClient();
    internals.p2pTransport = hybrid;
    expect(controller.allowP2pAsGuest()).toBe(true);
    controller.toggleP2p();
    expect(state.prefs.collabP2pAllowAsGuest).toBe(false);
    expect(hybrid.setP2pEnabled).toHaveBeenLastCalledWith(false);
    expect(ctx.prefsStore.savePrefs).toHaveBeenCalled();
    expect(toasts.at(-1)).toBe(COLLAB_MSG.P2P_DISABLED);
    controller.toggleP2p();
    expect(hybrid.setP2pEnabled).toHaveBeenLastCalledWith(true);
    expect(toasts.at(-1)).toBe(COLLAB_MSG.P2P_ENABLED);
  });

  it('"entrar em sala", "aceitar resposta" e "convidar sem servidor" abrem o painel (sem modal)', () => {
    const { controller, surface, internals } = controllerSetup();
    controller.openJoinRoom();
    expect(controller.isPopoverOpen()).toBe(true);
    expect(surface.querySelector('#collab-join-input')).not.toBeNull();
    controller.closePopover();
    controller.openInviteDirect();
    expect(internals.hostMode).toBe(COLLAB_HOST_MODE.P2P_DIRECT);
    expect(controller.isPopoverOpen()).toBe(true);
    controller.closePopover();
    controller.openAcceptAnswer();
    expect(controller.isPopoverOpen()).toBe(true);
  });
});

describe('D15: só a Sala P2P anuncia p2p-v1 e manda `p2p` ao servidor', () => {
  beforeEach(() => {
    FakeSocket.instances = [];
    vi.stubGlobal('WebSocket', FakeSocket);
  });

  function stubStartFetch() {
    const bodies: unknown[] = [];
    vi.stubGlobal('fetch', async (_url: string, init?: RequestInit) => {
      bodies.push(JSON.parse(init?.body as string));
      return new Response(
        JSON.stringify({
          room_id: 'room1',
          editor_url: '',
          viewer_url: '',
          host_token: 'h'.repeat(32),
          key: ROOM_KEY,
        }),
        { status: 200 },
      );
    });
    return bodies;
  }

  it.each([COLLAB_HOST_MODE.LOCAL, COLLAB_HOST_MODE.RELAY])('modo %s mantém o corpo da v0.6 (sem p2p/stun)', async (mode) => {
    const bodies = stubStartFetch();
    const { controller, internals } = controllerSetup();
    internals.hostMode = mode;
    await controller.startRoom();
    expect(bodies).toHaveLength(1);
    expect(bodies[0]).not.toHaveProperty('p2p');
    expect(bodies[0]).not.toHaveProperty('stun_servers');
    expect(controller.transportStatus()).toBeNull();
    FakeSocket.instances[0].open();
    const hello = JSON.parse(utf8Decode(FakeSocket.instances[0].sent[0].subarray(1)));
    expect(hello).not.toHaveProperty('capabilities');
    controller.leaveRoom();
  });

  it('Sala P2P com relay de sinalização manda p2p:true e a lista STUN configurada', async () => {
    const bodies = stubStartFetch();
    const { controller, internals, state } = controllerSetup();
    state.prefs.collabStunServers = ['stun:meu:3478'];
    internals.hostMode = COLLAB_HOST_MODE.P2P_RELAY;
    await controller.startRoom();
    expect(bodies[0]).toMatchObject({ p2p: true, stun_servers: ['stun:meu:3478'] });
    expect(controller.isP2pRoom()).toBe(true);
    controller.leaveRoom();
  });

  it('convite sem #h= entra sem anunciar p2p-v1; com #h= usa o transporte híbrido e anuncia', async () => {
    const { controller } = controllerSetup();
    const base = { baseUrl: 'http://127.0.0.1:3000', roomId: 'r1', token: 'a'.repeat(32), key: ROOM_KEY };
    await controller.joinFromLink(buildInviteLink(base));
    FakeSocket.instances[0].open();
    expect(JSON.parse(utf8Decode(FakeSocket.instances[0].sent[0].subarray(1)))).not.toHaveProperty('capabilities');
    expect(controller.transportStatus()).toBeNull();
    controller.leaveRoom();

    await controller.joinFromLink(buildInviteLink({ ...base, hostKey: HOST_KEY }));
    FakeSocket.instances[1].open();
    expect(JSON.parse(utf8Decode(FakeSocket.instances[1].sent[0].subarray(1)))).toMatchObject({
      capabilities: [COLLAB_CAPABILITY.P2P_V1],
    });
    expect(controller.transportStatus()).toBe('ws');
    expect(controller.transportStatusText()).toBe('Via relay');
    controller.leaveRoom();
  });

  it('com collab.p2p.allowAsGuest=false o convidado não anuncia p2p-v1', async () => {
    const { controller, state } = controllerSetup();
    state.prefs.collabP2pAllowAsGuest = false;
    await controller.joinFromLink(
      buildInviteLink({ baseUrl: 'http://127.0.0.1:3000', roomId: 'r1', token: 'a'.repeat(32), key: ROOM_KEY, hostKey: HOST_KEY }),
    );
    FakeSocket.instances[0].open();
    expect(JSON.parse(utf8Decode(FakeSocket.instances[0].sent[0].subarray(1)))).not.toHaveProperty('capabilities');
    controller.leaveRoom();
  });
});

describe('Sala direta no controlador', () => {
  beforeEach(() => {
    FakeSocket.instances = [];
    vi.stubGlobal('WebSocket', FakeSocket);
  });

  const directLink = buildInviteLink({
    baseUrl: '',
    roomId: vec.room_id,
    token: 'a'.repeat(32),
    key: ROOM_KEY,
    hostKey: HOST_KEY,
    offer: vec.offer.sealed_b64,
    offerSig: vec.offer.sig_b64,
  });

  function stubDirectHostFetch(acceptStatus = 200, acceptCode?: string) {
    const routes: string[] = [];
    vi.stubGlobal('fetch', async (url: string) => {
      routes.push(url);
      if (url === COLLAB_DIRECT_ROUTES.START) {
        return new Response(
          JSON.stringify({ room_id: 'room1', host_token: 'h'.repeat(32), key: ROOM_KEY, host_key: HOST_KEY, editor_url: '', viewer_url: '' }),
          { status: 200 },
        );
      }
      if (url === COLLAB_DIRECT_ROUTES.INVITE) {
        return new Response(JSON.stringify({ link: directLink, upgrade_id: 'u', role: 'editor', expires_in_ms: 600000 }), { status: 200 });
      }
      return new Response(JSON.stringify(acceptCode ? { code: acceptCode } : {}), { status: acceptStatus });
    });
    return routes;
  }

  it('Host: inicia a sala direta, gera o convite (texto + QR) e mostra o campo da resposta', async () => {
    const routes = stubDirectHostFetch();
    const { controller, internals, surface } = controllerSetup();
    internals.hostMode = COLLAB_HOST_MODE.P2P_DIRECT;
    await controller.startRoom();
    expect(routes).toEqual([COLLAB_DIRECT_ROUTES.START, COLLAB_DIRECT_ROUTES.INVITE]);
    controller.togglePopover();
    const html = internals.buildPopoverHtml();
    expect(html).toContain(directLink.replace(/&/g, '&amp;'));
    expect(html).toContain('collab-qr');
    expect(html).toContain(COLLAB_LABEL.ANSWER_LABEL);
    expect(html).toContain('collab-code');
    expect(surface.querySelector('#collab-answer-input')).not.toBeNull();
    // Sem WebSocket do relay: o navegador entra só no WS local, sem anunciar p2p-v1.
    FakeSocket.instances[0].open();
    expect(JSON.parse(utf8Decode(FakeSocket.instances[0].sent[0].subarray(1)))).not.toHaveProperty('capabilities');
    controller.leaveRoom();
  });

  it.each([
    [409, 'invite_used', 'Convite já usado'],
    [410, 'invite_expired', 'Convite expirado — gere um novo'],
    [400, 'invite_invalid', 'Convite inválido ou adulterado'],
  ])('Host: resposta recusada (%i) mostra "%s" inline, sem modal', async (status, code, message) => {
    stubDirectHostFetch(status, code);
    const { controller, internals, toasts } = controllerSetup();
    internals.hostMode = COLLAB_HOST_MODE.P2P_DIRECT;
    await controller.startRoom();
    controller.togglePopover();
    expect(await controller.acceptDirectAnswer('dbml-answer:x')).toBe(false);
    const html = internals.buildPopoverHtml();
    expect(html).toContain(message);
    expect(html).toContain('role="alert"');
    expect(toasts).not.toContain(message);
    controller.leaveRoom();
  });

  it('Host: resposta aceita avisa e limpa o convite de uso único', async () => {
    stubDirectHostFetch();
    const { controller, internals, toasts } = controllerSetup();
    internals.hostMode = COLLAB_HOST_MODE.P2P_DIRECT;
    await controller.startRoom();
    expect(await controller.acceptDirectAnswer('dbml-answer:ok')).toBe(true);
    expect(toasts.at(-1)).toBe(COLLAB_LABEL.ANSWER_ACCEPTED);
    expect(internals.buildPopoverHtml()).not.toContain(directLink.replace(/&/g, '&amp;'));
    controller.leaveRoom();
  });

  it('Host: servidor sem a rota (404) mostra "indisponível" e não deixa sala pendurada', async () => {
    vi.stubGlobal('fetch', async () => new Response('', { status: 404 }));
    const { controller, internals, toasts } = controllerSetup();
    internals.hostMode = COLLAB_HOST_MODE.P2P_DIRECT;
    await controller.startRoom();
    expect(controller.isActive()).toBe(false);
    expect(toasts.at(-1)).toBe(COLLAB_MSG.DIRECT_UNAVAILABLE);
  });

  it('Convidado: cola o convite, recebe o código de resposta (copiar + QR) e vê "Conectando direto…"', async () => {
    const pc = new FakePc();
    vi.stubGlobal('RTCPeerConnection', function () {
      return pc;
    });
    const { controller, internals } = controllerSetup();
    expect(await controller.joinFromLink(directLink)).toBe(true);
    expect(FakeSocket.instances).toHaveLength(0);
    const html = internals.buildPopoverHtml();
    expect(html).toContain(COLLAB_RTC.DIRECT_ANSWER_PREFIX);
    expect(html).toContain('copy-direct-answer');
    expect(html).toContain('collab-qr');
    expect(html).toContain('Conectando direto…');
    expect(html).not.toContain('force-relay');
    expect(controller.isPopoverOpen()).toBe(true);

    pc.openChannels();
    expect(controller.transportStatusText()).toBe('Direto (P2P)');
    controller.leaveRoom();
    expect(pc.closed).toBe(true);
  });

  it('Convidado: convite adulterado mostra "Convite inválido ou adulterado" e não cria conexão', async () => {
    const factory = vi.fn();
    vi.stubGlobal('RTCPeerConnection', factory);
    const { controller, internals } = controllerSetup();
    const tampered = directLink.replace(vec.offer.sig_b64, vec.offer.sig_b64.replace(/.$/, (c: string) => (c === 'A' ? 'B' : 'A')));
    expect(await controller.joinFromLink(tampered)).toBe(false);
    expect(factory).not.toHaveBeenCalled();
    expect(internals.buildPopoverHtml()).toContain('Convite inválido ou adulterado');
    expect(controller.isActive()).toBe(false);
  });

  it('Convidado: queda do link avisa "Conexão perdida — peça um novo convite"', async () => {
    const pc = new FakePc();
    vi.stubGlobal('RTCPeerConnection', function () {
      return pc;
    });
    const { controller, toasts } = controllerSetup();
    await controller.joinFromLink(directLink);
    pc.openChannels();
    pc.iceConnectionState = 'failed';
    pc.oniceconnectionstatechange?.({});
    expect(toasts.at(-1)).toBe('Conexão perdida — peça um novo convite');
    expect(controller.isActive()).toBe(false);
  });

  it('Convidado: o Host encerra a sala pelo canal P2P e o aviso é "encerrada pelo Host", não "Conexão perdida" (#260)', async () => {
    const pc = new FakePc();
    vi.stubGlobal('RTCPeerConnection', function () {
      return pc;
    });
    const { controller, toasts } = controllerSetup();
    await controller.joinFromLink(directLink);
    const { sync } = pc.openChannels();
    // o Host manda RoomClosed e só depois derruba o link
    const closed = encodeControlFrame({ type: 'room_closed', reason: 'Host stopped the room' });
    sync.onmessage?.({ data: closed.buffer.slice(closed.byteOffset, closed.byteOffset + closed.byteLength) });
    pc.iceConnectionState = 'failed';
    pc.oniceconnectionstatechange?.({});
    expect(toasts).toContain(COLLAB_MSG.ROOM_CLOSED);
    expect(toasts).not.toContain(COLLAB_MSG.DIRECT_CONNECTION_LOST);
    expect(controller.isActive()).toBe(false);
  });

  it('Convidado: sem conectar até o prazo avisa "Não foi possível conectar. Gere um convite novo."', async () => {
    vi.useFakeTimers();
    try {
      const pc = new FakePc();
      vi.stubGlobal('RTCPeerConnection', function () {
        return pc;
      });
      const { controller, toasts } = controllerSetup();
      await controller.joinFromLink(directLink);
      pc.iceConnectionState = 'failed';
      pc.oniceconnectionstatechange?.({});
      expect(controller.isActive()).toBe(true);
      vi.advanceTimersByTime(COLLAB_LIMITS.DIRECT_INVITE_TTL_MS);
      expect(toasts.at(-1)).toBe('Não foi possível conectar. Gere um convite novo.');
      expect(controller.isActive()).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});
