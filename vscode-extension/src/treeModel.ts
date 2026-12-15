import type { ConnectionGroup, ConnectionId, SavedConnection, SortedConnectionsView } from '../shared/saved-types.js';
import { ELEMENT_KIND, type DiagnosticMessage, type DiagramOutline, type DiagramSelection, type Range } from '../shared/protocol.js';
import { refElementName, refLabel } from '../shared/outline.js';
import {
  ENUMS_FOLDER_LABEL,
  PROBLEM_SEVERITY,
  type ProblemSeverity,
  type SavedConnectionsText,
  SQL_DIALECT,
  SQL_DIALECT_LABEL,
  TREE_NODE_ID_SEPARATOR,
  TREE_NODE_KIND,
  TREE_TEXT,
  type TreeNodeKind,
} from './constants.js';
import { needsWeakTlsWarning } from './weakTls.js';

/** Nó das árvores Schema, Relationships, Problems e Connections. Não depende da API `vscode`. */
export interface TreeNode {
  /** Estável entre atualizações (mantém o estado expandido). */
  readonly id: string;
  readonly kind: TreeNodeKind;
  readonly label: string;
  readonly description?: string;
  readonly tooltip?: string;
  /** Elemento do diagrama que este nó representa; ausente em grupos e na pasta de enums. */
  readonly element?: DiagramSelection;
  /** Só nos nós de problema: severidade e intervalo (0-based) no texto. */
  readonly problem?: { readonly severity: ProblemSeverity; readonly range: Range };
  /** Só nos nós de conexão salva: metadados sem senha. */
  readonly savedConnection?: SavedConnection;
  /** Só nos nós de grupo de conexões salvas. */
  readonly savedGroup?: ConnectionGroup;
  readonly inUse?: boolean;
  readonly weakTls?: boolean;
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

/** `usuario@host:porta/banco` (ou caminho do SQLite), nunca inclui senha. */
export function formatConnectionSummary(conn: SavedConnection): string {
  if (conn.dialect === SQL_DIALECT.SQLITE) return conn.path || TREE_TEXT.CONNECTION_INVALID;
  const user = conn.user ? `${conn.user}@` : '';
  const host = conn.host || 'localhost';
  const port = conn.port === null || conn.port === undefined ? '' : `:${conn.port}`;
  const database = conn.database ? `/${conn.database}` : '';
  return `${user}${host}${port}${database}`;
}

/** `host/db` (ou caminho SQLite) usado no `detail` do QuickPick "Conectar a…". */
export function formatConnectionHostDb(conn: SavedConnection): string {
  if (conn.dialect === SQL_DIALECT.SQLITE) return conn.path;
  const host = conn.host || 'localhost';
  const port = conn.port === null || conn.port === undefined ? '' : `:${conn.port}`;
  return conn.database ? `${host}${port}/${conn.database}` : `${host}${port}`;
}

/**
 * Monta a árvore de conexões salvas a partir de `sorted_saved_connections_view`.
 * - Sem grupos: lista plana (sem cabeçalho "Sem grupo").
 * - Com grupos: pastas ordenadas com colapso persistido, e "Sem grupo" no fim quando houver conexões soltas.
 */
export function buildSavedConnectionsModel(
  view: SortedConnectionsView,
  opts: { inUseConnectionId?: ConnectionId; text: SavedConnectionsText }
): TreeModel {
  const makeConnectionNode = (conn: SavedConnection): TreeNode => {
    const summary = formatConnectionSummary(conn);
    const inUse = opts.inUseConnectionId === conn.id;
    const weakTls = needsWeakTlsWarning(conn);
    const descParts = [summary];
    if (inUse) descParts.push(opts.text.itemInUse);
    if (weakTls) descParts.push(`$(warning) ${opts.text.itemWeakTls}`);

    const tooltipLines = [`${conn.name} (${SQL_DIALECT_LABEL[conn.dialect]})`, summary];
    if (conn.dialect !== SQL_DIALECT.SQLITE) {
      tooltipLines.push(conn.password_saved ? opts.text.itemPasswordSaved : opts.text.itemNoPassword);
    }
    if (inUse) tooltipLines.push(opts.text.itemInUse);
    if (weakTls) tooltipLines.push(opts.text.warnWeakTlsIndicator);

    return {
      id: nodeId(TREE_NODE_KIND.CONNECTION, conn.id),
      kind: TREE_NODE_KIND.CONNECTION,
      label: conn.name,
      description: descParts.join(' · '),
      tooltip: tooltipLines.join('\n'),
      savedConnection: conn,
      inUse,
      weakTls,
      children: [],
    };
  };

  if (view.groups.length === 0) {
    return makeModel(view.ungrouped.map(makeConnectionNode));
  }

  const roots: TreeNode[] = view.groups.map(({ group, connections }) => ({
    id: nodeId(TREE_NODE_KIND.CONNECTION_GROUP, group.id),
    kind: TREE_NODE_KIND.CONNECTION_GROUP,
    label: group.name,
    description: String(connections.length),
    savedGroup: group,
    children: connections.map(makeConnectionNode),
  }));

  if (view.ungrouped.length > 0) {
    roots.push({
      id: nodeId(TREE_NODE_KIND.UNGROUPED, TREE_NODE_KIND.UNGROUPED),
      kind: TREE_NODE_KIND.UNGROUPED,
      label: opts.text.groupNone,
      description: String(view.ungrouped.length),
      children: view.ungrouped.map(makeConnectionNode),
    });
  }

  return makeModel(roots);
}
