import { readShowLineage, readSidecarDetail, readSidecarPositions, toSidecarDetail } from './layout-sidecar.js';
import { buildEdgeModels, buildLineageModels, buildSceneModel, type EdgeModel, type LineageModel, type SceneModel } from './scene-model.js';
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

  constructor(private readonly parser: DbmParser) {
    this.session = new parser.Session();
    this.metrics = parser.layout_metrics();
    this.palette = parser.table_colors();
  }

  compute(source: string, layout: unknown): SceneModel {
    const analysis = this.session.analyze(source);
    this.lastAnalysis = analysis;
    this.applyDetail(layout);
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
    return readShowLineage(layout) ? model : { ...model, lineage: [] };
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

  /** Posições do auto-layout oficial do núcleo, ignorando o sidecar (tabelas e enums). */
  autoLayout(source: string): Record<string, WorldPoint> {
    return this.session.compute_scene(source, null).positions;
  }

  /** Comando semântico -> patch textual mínimo. */
  applyCommand(source: string, command: unknown): TextPatch {
    return this.parser.apply_command(source, command);
  }

  dispose(): void {
    this.session.free();
  }
}
