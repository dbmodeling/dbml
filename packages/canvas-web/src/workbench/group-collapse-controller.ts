/**
 * Recolher/expandir grupos no canvas (#196): ações do usuário (cada uma um passo de desfazer),
 * seleção de blocos, navegação até tabela escondida e arrasto do bloco. Espelha
 * `crates/app/src/canvas/group_collapse.rs`; o estado salvo é `groups.<nome>.collapsed` do sidecar.
 */

import { collapsedGroupNames, hiddenGroupOf, selectionGroups, swapHiddenSelection } from '../group-collapse';
import type { GroupBlock } from '../types';
import type { Pt } from './state';
import { WorkbenchPart } from './part';

export class GroupCollapseController extends WorkbenchPart {
  /** Bloco (na cena atual) de um grupo recolhido. */
  block(group: string): GroupBlock | undefined {
    return this.s.scene?.blocks?.find((b) => b.group === group);
  }

  /** Grupo recolhido que esconde `table` agora, se houver. */
  hiddenGroup(table: string): string | null {
    return hiddenGroupOf(this.s.scene, table);
  }

  /**
   * Aplica `edit` aos grupos recolhidos como uma mudança do usuário: um passo de desfazer, sidecar
   * gravado (e publicado na sala) e cena recalculada. Recusa no modo Comparar e para quem só vê a
   * sala. Recolher ou expandir nunca move tabela (D8). Devolve `true` se algo mudou.
   */
  private editCollapsed(edit: (names: Set<string>) => void): boolean {
    if (this.s.diff.status !== 'off' || this.ctx.collab.blockViewerEdit()) return false;
    const before = collapsedGroupNames(this.s.extraLayout.groups);
    const next = new Set(before);
    edit(next);
    const changed = [...new Set([...before, ...next])].filter((g) => before.has(g) !== next.has(g));
    if (!changed.length) return false;
    const snap = this.ctx.history.captureSnapshot();
    const applied: string[] = [];
    for (const group of changed) {
      if (this.ctx.doc.setGroupCollapsed(group, next.has(group))) applied.push(group);
    }
    if (!applied.length) return false;
    this.ctx.history.pushHistory({ ...snap, collapsedChanged: applied });
    this.ctx.doc.computeScene();
    this.ctx.render.scheduleRender();
    return true;
  }

  /** Botão da etiqueta ou do bloco: alterna um grupo. */
  toggleGroup(group: string): boolean {
    return this.editCollapsed((names) => {
      if (names.has(group)) names.delete(group);
      else names.add(group);
    });
  }

  /** "Grupo: recolher/expandir" (`Shift+K`): alterna cada grupo das tabelas ou blocos selecionados. */
  toggleSelectedGroups(): boolean {
    const groups = selectionGroups(this.s.selection, this.s.selectedBlocks, this.s.schema);
    if (!groups.length) return false;
    return this.editCollapsed((names) => {
      for (const group of groups) {
        if (names.has(group)) names.delete(group);
        else names.add(group);
      }
    });
  }

  /** "Grupos: recolher todos" / "Grupos: expandir todos". */
  setAllCollapsed(collapsed: boolean): boolean {
    const all = this.s.schema.groups.map((g) => g.name);
    return this.editCollapsed((names) => {
      for (const group of all) {
        if (collapsed) names.add(group);
        else names.delete(group);
      }
    });
  }

  /** `Enter` no canvas: expande os blocos selecionados. */
  expandSelectedBlocks(): boolean {
    const blocks = [...this.s.selectedBlocks];
    if (!blocks.length) return false;
    return this.editCollapsed((names) => blocks.forEach((g) => names.delete(g)));
  }

  /**
   * Navegar até uma tabela escondida expande o grupo antes (um passo). Devolve o grupo quando a
   * tabela continua escondida (Viewer da sala), para a vista focar o bloco.
   */
  revealTable(table: string): string | null {
    const group = this.hiddenGroup(table);
    if (!group) return null;
    return this.editCollapsed((names) => names.delete(group)) ? null : group;
  }

  /** Seleciona o bloco (`add` = Shift: soma ou tira da seleção atual). */
  selectBlock(group: string, add: boolean): void {
    if (!add) {
      this.s.selection = [];
      this.s.selectedBlocks = [];
    }
    this.s.selectedBlocks = this.s.selectedBlocks.includes(group)
      ? add ? this.s.selectedBlocks.filter((g) => g !== group) : this.s.selectedBlocks
      : [...this.s.selectedBlocks, group];
    this.s.selectedEnum = null;
    this.s.selectedRef = null;
    this.s.highlightedColumn = null;
  }

  /** Seleciona as tabelas do grupo (menu de contexto da etiqueta: as ações agem nele). */
  selectGroupTables(group: string): void {
    const tables = this.s.schema.groups.find((g) => g.name === group)?.tables ?? [];
    this.s.selection = tables.filter((t) => this.s.positions[t]);
    this.s.selectedBlocks = [];
    this.s.selectedEnum = null;
    this.s.selectedRef = null;
  }

  /**
   * Seleção coerente com a cena: tabela escondida dá lugar ao bloco, bloco expandido sai, e
   * relação, coluna destacada ou cartão do topo de tabela escondida são limpos.
   */
  syncSelection(): void {
    const next = swapHiddenSelection(this.s.selection, this.s.selectedBlocks, this.s.scene);
    this.s.selection = next.selection;
    this.s.selectedBlocks = next.blocks;
    if (!this.s.scene?.blocks?.length) return;
    const hidden = (t: string) => !!this.hiddenGroup(t);
    const ref = this.s.selectedRef;
    if (ref && (hidden(ref.from_table) || hidden(ref.to_table))) this.s.selectedRef = null;
    if (this.s.highlightedColumn && hidden(this.s.highlightedColumn[0])) this.s.highlightedColumn = null;
    if (this.s.top && hidden(this.s.top)) this.s.top = null;
  }

  /**
   * Desloca as tabelas do grupo (arrasto e setas no bloco, D4) pelo núcleo (`translate_group`) e
   * acompanha o bloco da cena, sem recalcular a cena inteira. Devolve as tabelas movidas.
   */
  translateGroup(group: string, dx: number, dy: number): string[] {
    const block = this.block(group);
    if (!block || (!dx && !dy)) return [];
    const session = this.ctx.doc.analysisSession();
    let moved: Record<string, Pt> | null = null;
    try {
      moved = session?.translate_group?.(this.s.positions, group, dx, dy) ?? null;
    } catch (e) {
      this.ctx.doc.wasmFailed('translate_group', e);
    }
    for (const name of block.tables) {
      const p = this.s.positions[name];
      if (!p) continue;
      const q = moved?.[name] ?? { x: p.x + dx, y: p.y + dy };
      p.x = q.x;
      p.y = q.y;
    }
    block.x += dx;
    block.y += dy;
    return block.tables;
  }
}
