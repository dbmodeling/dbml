/**
 * Pedido de área livre para a tabela nova (issue 251): ponto desejado no centro da janela visível,
 * obstáculos (cartões, enums e blocos) e a própria janela. Quem resolve é o núcleo
 * (`find_free_spot` do dbml-wasm, o mesmo `layout::find_free_spot` do Desktop).
 */

import { NEW_TABLE_ROWS } from './constants.js';
import type { SceneModel } from './scene-model.js';
import type { Rect, Size } from './scene-types.js';
import type { Viewport } from './viewport.js';

export interface FreeSpotRequest {
  /** Ponto desejado (canto superior esquerdo) e tamanho do cartão novo. */
  card: Rect;
  obstacles: Rect[];
  visible: Rect;
}

const toRect = ({ x, y, w, h }: Rect): Rect => ({ x, y, w, h });

export function newTableSpotRequest(scene: SceneModel, viewport: Viewport, size: Size, exclude?: string): FreeSpotRequest {
  const m = scene.metrics;
  const w = m.card_w;
  const h = m.header_h + m.row_h * NEW_TABLE_ROWS + m.card_footer_h;
  const visible = viewport.visibleRect(size);
  const card = { x: visible.x + visible.w / 2 - w / 2, y: visible.y + visible.h / 2 - h / 2, w, h };
  const obstacles = [...scene.tables.filter((t) => t.id !== exclude), ...scene.enums, ...scene.blocks].map(toRect);
  return { card, obstacles, visible };
}
