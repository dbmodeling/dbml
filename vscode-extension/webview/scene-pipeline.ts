import { GROUPED_LINK_KIND } from './constants.js';
import { readCollapsedGroups, readShowLineage, readSidecarDetail, readSidecarPositions, toSidecarDetail } from './layout-sidecar.js';
import {
  buildEdgeModels,
  buildGroupedLinkModels,
  buildLineageModels,
  buildSceneModel,
  collapsedMembership,
  withLinkCardinality,
  type EdgeModel,
  type GroupedLinkModel,
  type LineageModel,
  type SceneModel,
} from './scene-model.js';
import type { DbmParser, LayoutMetrics, SceneAnalysis, SceneSession, TextPatch, WorldPoint } from './scene-types.js';

const qualified = (t: { name: string; schema?: string | null }): string => (t.schema ? `${t.schema}.${t.name}` : t.name);

/**
 * Texto DBML + sidecar -> `SceneModel`, só com o núcleo Wasm: análise, auto-layout de fallback,
 * roteamento de arestas (dentro de `compute_scene`) e métricas/paleta canônicas.
 */
export class ScenePipeline {
  private readonly session: SceneSession;
  private readonly metrics: LayoutMetrics;
  private readonly palette: string[];
  private lastAnalysis: SceneAnalysis | undefined;
  /** Detalhe já entregue à sessão (JSON), para chamar `set_detail` só quando muda. */
  private appliedDetail = '{}';
  /** Grupos recolhidos já entregues à sessão (JSON ordenado), para chamar `set_collapsed_groups` só quando mudam. */
  private appliedCollapsed = '[]';
  /** Linhagem visível na última cena (as ligações agrupadas de linhagem seguem a mesma chave). */
  private showLineage = false;
  /** Grupo recolhido de cada tabela escondida na última cena (cardinalidade das ligações no arrasto). */
  private membership = new Map<string, string>();

  constructor(private readonly parser: DbmParser) {
    this.session = new parser.Session();
    this.metrics = parser.layout_metrics();
    this.palette = parser.table_colors();
  }

  compute(source: string, layout: unknown): SceneModel {
    const analysis = this.session.analyze(source);
    this.lastAnalysis = analysis;
    this.applyDetail(layout);
    this.applyCollapsed(layout);
    this.showLineage = readShowLineage(layout);
    const saved = readSidecarPositions(layout);
    const missing = analysis.schema.tables.some((t) => !(qualified(t) in saved));

    let positions: Record<string, WorldPoint> | null = saved;
    if (Object.keys(saved).length === 0) {
      positions = null;
    } else if (missing) {
      // Sidecar parcial (tabela nova): o auto-layout cobre as que faltam; as salvas valem sempre.
      positions = { ...this.session.compute_scene(source, null).positions, ...saved };
    }
    const scene = this.session.compute_scene(source, positions);
    const model = buildSceneModel({ analysis, scene, metrics: this.metrics, palette: this.palette });
    this.membership = collapsedMembership(model);
    return this.showLineage ? model : { ...model, lineage: [], groupedLinks: this.visibleLinks(model.groupedLinks) };
  }

  /** Grupos recolhidos do sidecar para a sessão: cenas, rotas e auto-layout seguintes já os respeitam. */
  private applyCollapsed(layout: unknown): void {
    const groups = [...readCollapsedGroups(layout)].sort();
    const key = JSON.stringify(groups);
    if (key === this.appliedCollapsed) return;
    this.appliedCollapsed = key;
    this.session.set_collapsed_groups?.(groups);
  }

  /** Sem linhagem visível, as ligações agrupadas de linhagem também somem. */
  private visibleLinks(links: GroupedLinkModel[]): GroupedLinkModel[] {
    return this.showLineage ? links : links.filter((l) => l.kind !== GROUPED_LINK_KIND.LINEAGE);
  }

  /** Nível de detalhe dos cartões (sidecar) para a sessão: as cenas e rotas seguintes já o respeitam. */
  private applyDetail(layout: unknown): void {
    const detail = toSidecarDetail(readSidecarDetail(layout)) ?? {};
    const key = JSON.stringify(detail);
    if (key === this.appliedDetail) return;
    this.appliedDetail = key;
    this.session.set_detail(detail);
  }

  /** Análise da última chamada a `compute` (esquema e diagnósticos). */
  get analysis(): SceneAnalysis | undefined {
    return this.lastAnalysis;
  }

  /** Paleta canônica de cores das tabelas (`table_colors()` do núcleo Wasm). */
  get colors(): readonly string[] {
    return this.palette;
  }

  /** Só as arestas para `positions`, sem reparse (a cada quadro do arrasto). */
  routeEdges(positions: Record<string, WorldPoint>): EdgeModel[] {
    return buildEdgeModels(this.session.route_edges(positions));
  }

  /** Linhagem para `positions`, como `routeEdges`. */
  routeLineage(positions: Record<string, WorldPoint>): LineageModel[] {
    return buildLineageModels(this.session.route_lineage_edges?.(positions) ?? []);
  }

  /** Ligações agrupadas (bloco) para `positions`, como `routeEdges`. */
  routeGroupedLinks(positions: Record<string, WorldPoint>): GroupedLinkModel[] {
    const links = buildGroupedLinkModels(this.session.route_grouped_links?.(positions) ?? []);
    return this.visibleLinks(withLinkCardinality(links, this.lastAnalysis?.schema.refs ?? [], this.membership));
  }

  /**
   * Posições do auto-layout oficial do núcleo, ignorando o sidecar (tabelas e enums). Com grupos
   * recolhidos, cada um vira um nó do tamanho do bloco e o arranjo interno sai de `current` (D7).
   */
  autoLayout(source: string, current?: Record<string, WorldPoint>): Record<string, WorldPoint> {
    if (this.appliedCollapsed !== '[]' && current && this.session.auto_layout) {
      return this.session.auto_layout(source, current).positions;
    }
    return this.session.compute_scene(source, null).positions;
  }

  /** Arrasto do bloco: todas as tabelas do grupo andam `(dx, dy)` (D4); sem a API, nada muda. */
  translateGroup(positions: Record<string, WorldPoint>, group: string, dx: number, dy: number): Record<string, WorldPoint> {
    return this.session.translate_group?.(positions, group, dx, dy) ?? positions;
  }

  /** Comando semântico -> patch textual mínimo. */
  applyCommand(source: string, command: unknown): TextPatch {
    return this.parser.apply_command(source, command);
  }

  dispose(): void {
    this.session.free();
  }
}
