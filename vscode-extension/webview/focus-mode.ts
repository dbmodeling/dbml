import { CLS, INTERACTION, NODE_KIND } from './constants.js';
import type { LinkEnd, SceneModel } from './scene-model.js';
import type { SceneRenderer } from './scene-renderer.js';

/** Chave de um bloco no conjunto do foco (as tabelas usam o próprio nome qualificado). */
export const focusBlockKey = (group: string): string => `${NODE_KIND.BLOCK}\u0000${group}`;
const endKey = (end: LinkEnd): string => (end.kind === NODE_KIND.BLOCK ? focusBlockKey(end.id) : end.id);

/**
 * Nós (tabelas visíveis e blocos) a até `hops` saltos de relação das `seeds` (inclui as próprias
 * `seeds`). Um bloco conta como vizinho se alguma das suas tabelas for: a ligação agrupada já o liga.
 */
export function neighborhood(model: SceneModel, seeds: readonly string[], hops: number): Set<string> {
  const pairs: Array<[string, string]> = [
    ...model.edges.map((e): [string, string] => [e.fromTable, e.toTable]),
    ...(model.groupedLinks ?? []).map((l): [string, string] => [endKey(l.from), endKey(l.to)]),
  ];
  const reached = new Set(seeds);
  let frontier = [...seeds];
  for (let step = 0; step < hops && frontier.length > 0; step++) {
    const next: string[] = [];
    for (const [x, y] of pairs) {
      for (const [a, b] of [
        [x, y],
        [y, x],
      ]) {
        if (frontier.includes(a) && !reached.has(b)) {
          reached.add(b);
          next.push(b);
        }
      }
    }
    frontier = next;
  }
  return reached;
}

type Renderer = Pick<SceneRenderer, 'toggleClass'> & Partial<Pick<SceneRenderer, 'toggleLinkClass'>>;

/**
 * Modo foco: com tabelas selecionadas, esmaece o que fica a mais de 1 ou 2 saltos de relação.
 * `cycle()` percorre desligado -> 1 salto -> 2 saltos -> desligado.
 */
export class FocusMode {
  private level = 0;
  private seeds: string[] = [];

  get hops(): number {
    return INTERACTION.FOCUS_HOPS[this.level];
  }

  get active(): boolean {
    return this.hops > 0;
  }

  /** Avança o ciclo usando `tables` como centro; sem tabelas, só desliga. */
  cycle(tables: readonly string[]): void {
    if (tables.length === 0) {
      this.level = 0;
    } else {
      this.seeds = [...tables];
      this.level = (this.level + 1) % INTERACTION.FOCUS_HOPS.length;
    }
  }

  /** Troca o centro do foco (a seleção mudou) sem mexer no nível. */
  reseed(tables: readonly string[]): void {
    this.seeds = [...tables];
  }

  off(): void {
    this.level = 0;
  }

  /** Pinta (ou limpa) o esmaecimento. Chamar depois de cada redesenho e a cada mudança de nível. */
  apply(model: SceneModel, renderer: Renderer): void {
    const keep = this.active ? neighborhood(model, this.seeds, this.hops) : undefined;
    for (const t of model.tables) renderer.toggleClass(NODE_KIND.TABLE, t.id, CLS.DIMMED, keep !== undefined && !keep.has(t.id));
    for (const e of model.enums) renderer.toggleClass(NODE_KIND.ENUM, e.id, CLS.DIMMED, keep !== undefined);
    for (const e of model.edges) {
      renderer.toggleClass(NODE_KIND.EDGE, e.id, CLS.DIMMED, keep !== undefined && !(keep.has(e.fromTable) && keep.has(e.toTable)));
    }
    for (const b of model.blocks ?? []) renderer.toggleClass(NODE_KIND.BLOCK, b.id, CLS.DIMMED, keep !== undefined && !keep.has(focusBlockKey(b.id)));
    for (const l of model.groupedLinks ?? []) {
      renderer.toggleLinkClass?.(l.id, CLS.DIMMED, keep !== undefined && !(keep.has(endKey(l.from)) && keep.has(endKey(l.to))));
    }
  }
}
