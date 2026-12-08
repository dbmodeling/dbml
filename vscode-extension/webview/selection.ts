import { CLS, type NodeKind } from './constants.js';
import type { SceneRenderer } from './scene-renderer.js';

/** Elemento do diagrama selecionado (`kind` e `id` iguais aos `data-kind`/`data-name` do SVG). */
export interface SelectedNode {
  kind: NodeKind;
  id: string;
}

type Renderer = Pick<SceneRenderer, 'toggleClass' | 'elementFor'>;

const keyOf = (n: SelectedNode): string => `${n.kind}\u0000${n.id}`;
const sameList = (a: readonly SelectedNode[], b: readonly SelectedNode[]): boolean =>
  a.length === b.length && a.every((n, i) => keyOf(n) === keyOf(b[i]));

/**
 * Estado de seleção do canvas (um ou vários elementos; o último é o "principal" que o host vê).
 * Pinta `dbm-selected` nos elementos e avisa quando a lista muda. Não conhece protocolo nem DOM de eventos.
 */
export class SelectionController {
  private nodes: SelectedNode[] = [];

  constructor(
    private readonly renderer: Renderer,
    private readonly onChange: (all: readonly SelectedNode[]) => void
  ) {}

  get all(): readonly SelectedNode[] {
    return this.nodes;
  }

  get primary(): SelectedNode | undefined {
    return this.nodes[this.nodes.length - 1];
  }

  has(node: SelectedNode): boolean {
    return this.nodes.some((n) => keyOf(n) === keyOf(node));
  }

  set(nodes: readonly SelectedNode[]): void {
    this.replace([...nodes]);
  }

  /** Shift+clique: inclui ou remove um elemento da seleção. */
  toggle(node: SelectedNode): void {
    this.replace(this.has(node) ? this.nodes.filter((n) => keyOf(n) !== keyOf(node)) : [...this.nodes, node]);
  }

  clear(): void {
    this.replace([]);
  }

  /** Depois de redesenhar a cena: descarta o que sumiu e repinta o resto. */
  refresh(): void {
    const alive = this.nodes.filter((n) => this.renderer.elementFor(n.kind, n.id) !== undefined);
    for (const n of alive) this.renderer.toggleClass(n.kind, n.id, CLS.SELECTED, true);
    if (!sameList(alive, this.nodes)) {
      this.nodes = alive;
      this.onChange(this.nodes);
    }
  }

  private replace(next: SelectedNode[]): void {
    if (sameList(next, this.nodes)) return;
    for (const n of this.nodes) this.renderer.toggleClass(n.kind, n.id, CLS.SELECTED, false);
    this.nodes = next;
    for (const n of next) this.renderer.toggleClass(n.kind, n.id, CLS.SELECTED, true);
    this.onChange(this.nodes);
  }
}
