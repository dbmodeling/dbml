/**
 * Grupos recolhidos no sidecar (`groups.<nome>.collapsed`): funções puras de leitura, gravação e
 * renomeação. O mapa é o mesmo da cor do grupo; `collapsed: false` não é gravado e a entrada que
 * fica sem campos some.
 */

import type { SidecarLayout } from './types';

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
