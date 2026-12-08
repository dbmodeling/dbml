import { NAV_CROSS_AXIS_WEIGHT, type Direction, type NodeKind } from './constants.js';
import type { Rect } from './scene-types.js';

export interface NavNode extends Rect {
  kind: NodeKind;
  id: string;
}

const center = (r: Rect): { x: number; y: number } => ({ x: r.x + r.w / 2, y: r.y + r.h / 2 });

/**
 * Vizinho de `from` na direção `dir` (setas do teclado). Escolhe o cartão mais próximo no sentido da seta,
 * penalizando o desvio lateral. Sem `from`, devolve o primeiro; sem vizinho, `undefined` (o foco fica onde está).
 */
export function nextNode(nodes: readonly NavNode[], from: { kind: NodeKind; id: string } | undefined, dir: Direction): NavNode | undefined {
  const current = from ? nodes.find((n) => n.kind === from.kind && n.id === from.id) : undefined;
  if (!current) return nodes[0];
  const origin = center(current);
  let best: NavNode | undefined;
  let bestScore = Infinity;
  for (const node of nodes) {
    if (node === current) continue;
    const c = center(node);
    const dx = c.x - origin.x;
    const dy = c.y - origin.y;
    const along = dx * dir.x + dy * dir.y;
    if (along <= 0) continue;
    const cross = Math.abs(dx * dir.y - dy * dir.x);
    const score = along + NAV_CROSS_AXIS_WEIGHT * cross;
    if (score < bestScore) {
      best = node;
      bestScore = score;
    }
  }
  return best;
}
