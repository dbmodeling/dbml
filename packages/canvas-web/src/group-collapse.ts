/**
 * Grupos recolhidos no sidecar (`groups.<nome>.collapsed`): funções puras de leitura, gravação e
 * renomeação. O mapa é o mesmo da cor do grupo; `collapsed: false` não é gravado e a entrada que
 * fica sem campos some.
 */

import { qualifiedTableName, type SceneGeometry, type Schema, type SidecarLayout } from './types';

export type GroupLayoutMap = NonNullable<SidecarLayout['groups']>;

/** Nomes dos grupos com `collapsed: true`. Não confere se o grupo existe no esquema. */
export function collapsedGroupNames(groups: GroupLayoutMap | undefined): Set<string> {
  const names = new Set<string>();
  for (const [name, entry] of Object.entries(groups ?? {})) {
    if (entry?.collapsed === true) names.add(name);
  }
  return names;
}

/** Mapa com o recolhimento de `name` ajustado; `undefined` quando nenhum grupo sobra. */
export function withGroupCollapsed(
  groups: GroupLayoutMap | undefined,
  name: string,
  collapsed: boolean,
): GroupLayoutMap | undefined {
  const next: GroupLayoutMap = { ...(groups ?? {}) };
  const { collapsed: _drop, ...rest } = next[name] ?? {};
  const entry = collapsed ? { ...rest, collapsed: true } : rest;
  if (Object.keys(entry).length > 0) next[name] = entry;
  else delete next[name];
  return Object.keys(next).length > 0 ? next : undefined;
}

/** Leva a entrada do grupo (cor e recolhimento) para o novo nome; sem entrada, devolve o mesmo mapa. */
export function renameGroupEntry(groups: GroupLayoutMap | undefined, from: string, to: string): GroupLayoutMap | undefined {
  if (!groups || from === to || !(from in groups)) return groups;
  const { [from]: entry, ...rest } = groups;
  return { ...rest, [to]: entry };
}

// ───────────── regras do canvas (espelham `crates/app/src/canvas/group_collapse.rs`) ─────────────

/** Grupo recolhido que esconde `table` (nome qualificado) na cena, se houver. */
export function hiddenGroupOf(scene: SceneGeometry | null | undefined, table: string): string | null {
  return scene?.tables.find((tv) => tv.name === table)?.collapsed_in ?? null;
}

/**
 * Seleção coerente com os blocos: tabela escondida dá lugar ao bloco do seu grupo e bloco que já
 * não existe sai da seleção.
 */
export function swapHiddenSelection(
  selection: readonly string[],
  blocks: readonly string[],
  scene: SceneGeometry | null | undefined,
): { selection: string[]; blocks: string[] } {
  const live = new Set((scene?.blocks ?? []).map((b) => b.group));
  const nextBlocks = blocks.filter((g) => live.has(g));
  const kept: string[] = [];
  for (const name of selection) {
    const group = hiddenGroupOf(scene, name);
    if (!group) kept.push(name);
    else if (!nextBlocks.includes(group)) nextBlocks.push(group);
  }
  return { selection: kept, blocks: nextBlocks };
}

/** Grupos da seleção: o das tabelas selecionadas e os blocos selecionados, sem repetir. */
export function selectionGroups(selection: readonly string[], blocks: readonly string[], schema: Schema): string[] {
  const out: string[] = [];
  const add = (group: string) => {
    if (!out.includes(group)) out.push(group);
  };
  for (const table of selection) {
    const group = schema.groups.find((g) => g.tables.includes(table));
    if (group) add(group.name);
  }
  blocks.forEach(add);
  return out;
}

/**
 * Grupos recolhidos que ganharam tabela existente de `prev` para `next`; grupo novo e nomes que
 * ainda não existem em `tables` não contam.
 */
export function grownCollapsedGroups(prev: Schema, next: Schema, collapsed: ReadonlySet<string>): string[] {
  const prevExisting = new Set(prev.tables.map(qualifiedTableName));
  const nextExisting = new Set(next.tables.map(qualifiedTableName));
  return next.groups
    .filter((g) => collapsed.has(g.name))
    .filter((g) => {
      const old = prev.groups.find((o) => o.name === g.name);
      if (!old) return false;
      const oldExisting = new Set(old.tables.filter((t) => prevExisting.has(t)));
      return g.tables.some((t) => nextExisting.has(t) && !oldExisting.has(t));
    })
    .map((g) => g.name);
}

/** Se exatamente um grupo trocou de nome entre `prev` e `next`, devolve `[antigo, novo]`. */
export function renamedGroupPair(prev: Schema, next: Schema): [string, string] | null {
  const prevSet = new Set(prev.groups.map((g) => g.name));
  const nextSet = new Set(next.groups.map((g) => g.name));
  const removed = [...prevSet].filter((name) => !nextSet.has(name));
  const added = [...nextSet].filter((name) => !prevSet.has(name));
  return removed.length === 1 && added.length === 1 ? [removed[0], added[0]] : null;
}

/** Modo Foco: o bloco é vizinho se alguma de suas tabelas estiver no subgrafo. */
export function blockInFocus(scene: SceneGeometry | null | undefined, group: string, focusTables: ReadonlySet<string>): boolean {
  const block = scene?.blocks?.find((b) => b.group === group);
  return !!block && block.tables.some((t) => focusTables.has(t));
}
