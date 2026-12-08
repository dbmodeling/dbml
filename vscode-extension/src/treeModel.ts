import { ELEMENT_KIND, type DiagnosticMessage, type DiagramOutline, type DiagramSelection, type Range } from '../shared/protocol.js';
import { refElementName, refLabel } from '../shared/outline.js';
import { parseConnectionString } from './connectionString.js';
import {
  ENUMS_FOLDER_LABEL,
  PROBLEM_SEVERITY,
  type ProblemSeverity,
  SQL_DIALECT_LABEL,
  TREE_NODE_ID_SEPARATOR,
  TREE_NODE_KIND,
  TREE_TEXT,
  type TreeNodeKind,
} from './constants.js';
import type { IntrospectRequest } from './introspect.js';

/** Nó das árvores Schema/Relationships. Não depende da API `vscode`. */
export interface TreeNode {
  /** Estável entre atualizações (mantém o estado expandido). */
  readonly id: string;
  readonly kind: TreeNodeKind;
  readonly label: string;
  readonly description?: string;
  /** Elemento do diagrama que este nó representa; ausente em grupos e na pasta de enums. */
  readonly element?: DiagramSelection;
  /** Só nos nós de problema: severidade e intervalo (0-based) no texto. */
  readonly problem?: { readonly severity: ProblemSeverity; readonly range: Range };
  /** Só nos nós de conexão: o banco da conexão guardada. */
  readonly connection?: { readonly dialect: IntrospectRequest['dialect'] };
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
    description: TREE_TEXT.columns(table.columns.length),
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
    description: TREE_TEXT.tables((grouped.get(g.name) ?? []).length),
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
        description: TREE_TEXT.values(e.values.length),
        element: { kind: ELEMENT_KIND.ENUM, name: e.name },
        children: [],
      })),
    });
  }
  return makeModel(roots);
}

export { refElementName, refLabel };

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

const toSeverity = (value: string): ProblemSeverity =>
  value === PROBLEM_SEVERITY.ERROR || value === PROBLEM_SEVERITY.WARNING ? value : PROBLEM_SEVERITY.INFO;

/** Uma linha por diagnóstico do documento ativo, na ordem recebida. */
export function buildProblemsModel(problems: readonly DiagnosticMessage[]): TreeModel {
  const roots: TreeNode[] = problems.map((problem, index) => ({
    id: nodeId(TREE_NODE_KIND.PROBLEM, String(index)),
    kind: TREE_NODE_KIND.PROBLEM,
    label: problem.message,
    description: TREE_TEXT.problemLine(problem.range.start.line + 1),
    problem: { severity: toSeverity(problem.severity), range: problem.range },
    children: [],
  }));
  return makeModel(roots);
}

/** Conexão guardada no `SecretStorage`; a string de conexão nunca vai para o nó. */
export interface SavedConnection {
  readonly dialect: IntrospectRequest['dialect'];
  readonly connectionString: string;
}

/** `usuario@host:porta/banco`, sem senha. */
function connectionSummary(connection: SavedConnection): string {
  try {
    const request = parseConnectionString(connection.dialect, connection.connectionString);
    const user = request.user ? `${request.user}@` : '';
    const port = request.port === null ? '' : `:${request.port}`;
    const database = request.database ? `/${request.database}` : '';
    return `${user}${request.host}${port}${database}`;
  } catch {
    return TREE_TEXT.CONNECTION_INVALID;
  }
}

/** Uma linha por banco com conexão guardada. */
export function buildConnectionsModel(connections: readonly SavedConnection[]): TreeModel {
  const roots: TreeNode[] = connections.map((connection) => ({
    id: nodeId(TREE_NODE_KIND.CONNECTION, connection.dialect),
    kind: TREE_NODE_KIND.CONNECTION,
    label: SQL_DIALECT_LABEL[connection.dialect],
    description: connectionSummary(connection),
    connection: { dialect: connection.dialect },
    children: [],
  }));
  return makeModel(roots);
}
