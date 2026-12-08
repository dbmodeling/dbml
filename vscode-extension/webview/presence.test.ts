import { describe, expect, it } from 'vitest';
import { DIAGRAM_EVENT, parseHostMessage, type CollabPeerView } from '../shared/protocol.js';
import { COLLAB_DRAW } from './constants.js';
import { CursorSmoother, followViewport, presenceFrame, truncateName } from './presence.js';
import { Viewport } from './viewport.js';

const peer = (over: Partial<CollabPeerView> = {}): CollabPeerView => ({ id: 'p1', name: 'Ana', color: '#00b1ba', role: 'editor', ...over });
const table = { x: 100, y: 50, w: 200, h: 120 };

describe('presença no webview (lógica pura)', () => {
  it('cursor remoto: coordenadas de mundo viram tela pelo viewport local', () => {
    const vp = new Viewport({ zoom: 2, panX: 10, panY: 20 });
    const frame = presenceFrame([peer({ cursor: { x: 5, y: 7 } })], () => undefined, vp, () => undefined);
    expect(frame.cursors).toEqual([{ id: 'p1', name: 'Ana', color: '#00b1ba', x: 20, y: 34 }]);
  });

  it('LERP: aproxima por fração a cada quadro e encaixa perto do alvo; peers que saem são esquecidos', () => {
    const smoother = new CursorSmoother();
    const targets = new Map([['p1', { x: 0, y: 0 }]]);
    expect(smoother.step(targets, COLLAB_DRAW.LERP_FACTOR)).toBe(true);
    targets.set('p1', { x: 100, y: 0 });
    expect(smoother.step(targets, COLLAB_DRAW.LERP_FACTOR)).toBe(false);
    expect(smoother.get('p1')).toEqual({ x: 30, y: 0 });
    for (let i = 0; i < 100 && !smoother.step(targets, COLLAB_DRAW.LERP_FACTOR); i += 1);
    expect(smoother.get('p1')).toEqual({ x: 100, y: 0 });
    smoother.step(new Map(), COLLAB_DRAW.LERP_FACTOR);
    expect(smoother.get('p1')).toBeUndefined();
  });

  it('halo de 2 px na tabela arrastada (prioridade) ou selecionada; tabela desconhecida não desenha', () => {
    const vp = new Viewport({ zoom: 1, panX: 0, panY: 0 });
    const bounds = (name: string) => (name === 'users' ? table : undefined);
    const frame = presenceFrame(
      [peer({ selected: 'posts', dragging: 'users' }), peer({ id: 'p2', selected: 'ghost' })],
      () => undefined,
      vp,
      bounds
    );
    const gap = COLLAB_DRAW.HALO_GAP;
    expect(frame.halos).toEqual([
      { id: 'p1', name: 'Ana', color: '#00b1ba', x: 100 - gap, y: 50 - gap, w: 200 + 2 * gap, h: 120 + 2 * gap },
    ]);
  });

  it('Seguir: aplica o viewport do peer seguido; sem viewport ou sem peer, nada', () => {
    const peers = [peer({ viewport: { pan_x: -40, pan_y: 15, zoom: 1.5 } }), peer({ id: 'p2' })];
    const vp = followViewport('p1', peers);
    expect(vp && { zoom: vp.zoom, panX: vp.panX, panY: vp.panY }).toEqual({ zoom: 1.5, panX: -40, panY: 15 });
    expect(followViewport('p2', peers)).toBeUndefined();
    expect(followViewport(null, peers)).toBeUndefined();
  });

  it('nome longo é truncado na pílula', () => {
    expect(truncateName('x'.repeat(40)).length).toBe(COLLAB_DRAW.NAME_MAX_CHARS + 1);
    expect(truncateName('Ana')).toBe('Ana');
  });

  it('o protocolo rejeita coordenadas não finitas e cores fora do formato', () => {
    const msg = parseHostMessage({
      type: DIAGRAM_EVENT.COLLAB_STATE,
      active: true,
      role: 'editor',
      readOnly: false,
      following: null,
      peers: [
        { id: 'ok', name: 'A', color: '#589aed', role: 'host', cursor: { x: 1, y: 2 } },
        { id: 'nan', name: 'B', color: '#589aed', role: 'host', cursor: { x: Number.NaN, y: 2 }, viewport: { pan_x: 0, pan_y: 0, zoom: Infinity } },
        { id: 'css', name: 'C', color: 'red;background:url(x)', role: 'host' },
      ],
    });
    expect(msg && msg.type === DIAGRAM_EVENT.COLLAB_STATE && msg.peers.map((p) => [p.id, p.cursor, p.viewport])).toEqual([
      ['ok', { x: 1, y: 2 }, undefined],
      ['nan', undefined, undefined],
    ]);
    expect(parseHostMessage({ type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables: { a: { x: 1, y: 2 }, b: { x: Infinity, y: 0 } } })).toEqual({
      type: DIAGRAM_EVENT.COLLAB_LAYOUT,
      tables: { a: { x: 1, y: 2 } },
    });
  });
});
