import { refElementName, refLabel } from '../shared/outline.js';
import type { DiagramOutline, DiagnosticMessage, OutlineRef } from '../shared/protocol.js';
import { QUALIFIER_SEPARATOR, REF_KIND_OPERATOR } from './constants.js';
import type { EdgeModel } from './scene-model.js';
import type { SceneAnalysis, SchemaEndpoint } from './scene-types.js';

const qualify = (schema: string | null | undefined, name: string): string =>
  schema ? `${schema}${QUALIFIER_SEPARATOR}${name}` : name;

function endpoint(end: SchemaEndpoint): OutlineRef['from'] {
  return {
    table: qualify(end.schema, end.table),
    columns: end.columns && end.columns.length > 0 ? [...end.columns] : [end.column],
  };
}

/** Estrutura do esquema que o host usa nas views Schema e Relationships (`outline`). */
export function buildOutline(analysis: SceneAnalysis): DiagramOutline {
  const { tables, groups, enums = [], refs = [] } = analysis.schema;
  const groupOf = new Map<string, string>();
  for (const g of groups) for (const t of g.tables) if (!groupOf.has(t)) groupOf.set(t, g.name);
  return {
    groups: groups.map((g) => ({ name: g.name, tables: [...g.tables] })),
    tables: tables.map((t) => {
      const name = qualify(t.schema, t.name);
      const group = groupOf.get(name) ?? groupOf.get(t.name);
      return {
        name,
        ...(group === undefined ? {} : { group }),
        columns: t.columns.map((c) => ({ name: c.name, type: c.ty, ...(c.pk ? { pk: true } : {}) })),
      };
    }),
    enums: enums.map((e) => ({ name: qualify(e.schema, e.name), values: e.values.map((v) => v.name) })),
    refs: refs.map((r) => ({
      from: endpoint(r.from),
      to: endpoint(r.to),
      relation: REF_KIND_OPERATOR[r.kind] ?? r.kind,
    })),
  };
}

/** Diagnósticos no formato do protocolo (o host mostra no painel Problems). */
export function buildDiagnostics(analysis: SceneAnalysis): DiagnosticMessage[] {
  return analysis.diagnostics.map((d) => ({ severity: d.severity, message: d.message, range: d.range }));
}

/** Nome com o qual a seleção de uma aresta é publicada: o nome da ref no outline, ou o rótulo da relação. */
export function edgeSelectionName(edge: EdgeModel, outline: DiagramOutline | undefined): string {
  const ref = outline?.refs.find((r) => refLabel(r) === edge.refLabel);
  return ref ? refElementName(ref) : edge.refLabel;
}

/** Aresta pedida pelo host em `reveal`: por rótulo (`orders.user_id → users.id`) ou pelo nome declarado da ref. */
export function findEdgeByName(
  name: string,
  edges: readonly EdgeModel[],
  outline: DiagramOutline | undefined
): EdgeModel | undefined {
  const byLabel = edges.find((e) => e.refLabel === name);
  if (byLabel) return byLabel;
  const ref = outline?.refs.find((r) => r.name === name);
  return ref ? edges.find((e) => e.refLabel === refLabel(ref)) : undefined;
}
