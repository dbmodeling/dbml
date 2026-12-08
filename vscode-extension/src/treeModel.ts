import { ELEMENT_KIND, type DiagramOutline, type DiagramSelection, type OutlineRef, type OutlineRefEnd } from '../shared/protocol.js';
import {
  ENUMS_FOLDER_LABEL,
  REF_ARROW,
  REF_COLUMNS_JOIN,
  REF_END_SEPARATOR,
  TREE_NODE_ID_SEPARATOR,
  TREE_NODE_KIND,
  type TreeNodeKind,
} from './constants.js';

/** Nó das árvores Schema/Relationships. Não depende da API `vscode`. */
export interface TreeNode {
  /** Estável entre atualizações (mantém o estado expandido). */
  readonly id: string;
  readonly kind: TreeNodeKind;
  readonly label: string;
  readonly description?: string;
  /** Elemento do diagrama que este nó representa; ausente em grupos e na pasta de enums. */
  readonly element?: DiagramSelection;
  readonly children: readonly TreeNode[];
  parent?: TreeNode;
}

export interface TreeModel {
  readonly roots: readonly TreeNode[];
  /** Nó do elemento do diagrama, se existir na árvore. */
  find(element: DiagramSelection): TreeNode | undefined;
}

const nodeId = (kind: TreeNodeKind, name: string): string => `${kind}${TREE_NODE_ID_SEPARATOR}${name}`;
const elementKey = (e: DiagramSelection): string => nodeId(e.kind, e.name);

function adopt(parent: TreeNode | undefined, nodes: readonly TreeNode[]): void {
  for (const node of nodes) {
    node.parent = parent;
    adopt(node, node.children);
  }
}

function makeModel(roots: readonly TreeNode[]): TreeModel {
  adopt(undefined, roots);
  const byElement = new Map<string, TreeNode>();
  const index = (nodes: readonly TreeNode[]): void => {
    for (const node of nodes) {
      if (node.element) byElement.set(elementKey(node.element), node);
      index(node.children);
    }
  };
  index(roots);
  return { roots, find: (element) => byElement.get(elementKey(element)) };
}

const EMPTY_OUTLINE: DiagramOutline = { groups: [], tables: [], enums: [], refs: [] };
export const emptyOutline = (): DiagramOutline => EMPTY_OUTLINE;

/** Grupos → Tabelas, Tabelas sem grupo, pasta Enums. */
export function buildSchemaModel(outline: DiagramOutline): TreeModel {
  const groupNames = new Set(outline.groups.map((g) => g.name));
  const listed = new Map<string, string>();
  for (const group of outline.groups) for (const table of group.tables) if (!listed.has(table)) listed.set(table, group.name);
  const groupOf = (table: { name: string; group?: string }): string | undefined =>
    listed.get(table.name) ?? (table.group !== undefined && groupNames.has(table.group) ? table.group : undefined);

  const tableNode = (table: DiagramOutline['tables'][number]): TreeNode => ({
    id: nodeId(TREE_NODE_KIND.TABLE, table.name),
    kind: TREE_NODE_KIND.TABLE,
    label: table.name,
    description: String(table.columns.length),
    element: { kind: ELEMENT_KIND.TABLE, name: table.name },
    children: [],
  });

  const grouped = new Map<string, TreeNode[]>();
  const loose: TreeNode[] = [];
  for (const table of outline.tables) {
    const group = groupOf(table);
    if (group === undefined) loose.push(tableNode(table));
    else grouped.set(group, [...(grouped.get(group) ?? []), tableNode(table)]);
  }

  const roots: TreeNode[] = outline.groups.map((g) => ({
    id: nodeId(TREE_NODE_KIND.GROUP, g.name),
    kind: TREE_NODE_KIND.GROUP,
    label: g.name,
    children: grouped.get(g.name) ?? [],
  }));
  roots.push(...loose);
  if (outline.enums.length > 0) {
    roots.push({
      id: nodeId(TREE_NODE_KIND.ENUMS_FOLDER, ENUMS_FOLDER_LABEL),
      kind: TREE_NODE_KIND.ENUMS_FOLDER,
      label: ENUMS_FOLDER_LABEL,
      children: outline.enums.map((e) => ({
        id: nodeId(TREE_NODE_KIND.ENUM, e.name),
        kind: TREE_NODE_KIND.ENUM,
        label: e.name,
        description: String(e.values.length),
        element: { kind: ELEMENT_KIND.ENUM, name: e.name },
        children: [],
      })),
    });
  }
  return makeModel(roots);
}

function refEndLabel(end: OutlineRefEnd): string {
  const columns =
    end.columns.length === 1 ? end.columns[0] : `(${end.columns.join(REF_COLUMNS_JOIN)})`;
  return `${end.table}${REF_END_SEPARATOR}${columns}`;
}

/** Rótulo de uma ref: `orders.user_id → users.id`. */
export function refLabel(ref: OutlineRef): string {
  return `${refEndLabel(ref.from)} ${REF_ARROW} ${refEndLabel(ref.to)}`;
}

/** Nome com o qual o host pede ao diagrama para revelar a ref: o nome declarado, ou o próprio rótulo. */
export const refElementName = (ref: OutlineRef): string => ref.name ?? refLabel(ref);

/** Uma linha por ref. */
export function buildRelationshipsModel(outline: DiagramOutline): TreeModel {
  const seen = new Set<string>();
  const roots: TreeNode[] = outline.refs.map((ref, index) => {
    const name = refElementName(ref);
    // Duas refs idênticas gerariam o mesmo id (o VS Code rejeita ids repetidos).
    const base = nodeId(TREE_NODE_KIND.REF, name);
    const id = seen.has(base) ? `${base}${TREE_NODE_ID_SEPARATOR}${index}` : base;
    seen.add(base);
    return {
      id,
      kind: TREE_NODE_KIND.REF,
      label: refLabel(ref),
      description: ref.relation,
      element: { kind: ELEMENT_KIND.REF, name },
      children: [],
    };
  });
  return makeModel(roots);
}
