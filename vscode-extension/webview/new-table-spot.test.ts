import { describe, expect, it } from 'vitest';
import { NEW_TABLE_ROWS } from './constants.js';
import { newTableSpotRequest } from './new-table-spot.js';
import type { SceneModel } from './scene-model.js';
import type { LayoutMetrics } from './scene-types.js';
import { Viewport } from './viewport.js';

const METRICS = { card_w: 260, header_h: 44, row_h: 30, card_footer_h: 8 } as LayoutMetrics;

function scene(tables: Array<{ id: string; x: number; y: number }>): SceneModel {
  return {
    tables: tables.map((t) => ({ ...t, w: 260, h: 82 })),
    enums: [{ id: 'status', x: 900, y: 900, w: 200, h: 100 }],
    blocks: [{ id: 'core', x: -900, y: -900, w: 300, h: 100 }],
    metrics: METRICS,
  } as unknown as SceneModel;
}

describe('tabela nova numa área livre da parte visível (issue 251)', () => {
  it('pede o centro da janela visível, com o tamanho do cartão novo', () => {
    const req = newTableSpotRequest(scene([]), new Viewport({ zoom: 2, panX: -200, panY: -100 }), { w: 1000, h: 600 });
    expect(req.visible).toEqual({ x: 100, y: 50, w: 500, h: 300 });
    const h = METRICS.header_h + METRICS.row_h * NEW_TABLE_ROWS + METRICS.card_footer_h;
    expect(req.card).toEqual({ x: 350 - 130, y: 200 - h / 2, w: 260, h });
  });

  it('cartões, enums e blocos são obstáculos; a própria tabela nova não', () => {
    const req = newTableSpotRequest(scene([{ id: 'users', x: 0, y: 0 }, { id: 'new_table', x: 10, y: 10 }]), new Viewport(), { w: 800, h: 600 }, 'new_table');
    expect(req.obstacles).toEqual([
      { x: 0, y: 0, w: 260, h: 82 },
      { x: 900, y: 900, w: 200, h: 100 },
      { x: -900, y: -900, w: 300, h: 100 },
    ]);
  });
});
