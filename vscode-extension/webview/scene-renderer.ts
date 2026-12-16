import {
  ARIA_TRUE,
  ATTR,
  CLS,
  COLUMN_ICON_PATH,
  CSS_DISPLAY_NONE,
  CSS_DISPLAY_SHOWN,
  DATA,
  DRAW,
  GRID_PATTERN_ID,
  GRID_PATTERN_REF,
  groupCollapseText,
  LABEL,
  MARK,
  NODE_KIND,
  PATTERN_UNITS_USER_SPACE,
  ROLE,
  SIZE_FULL,
  SNAP_AXIS,
  SVG_NS,
  SVG_TAG,
  TABINDEX_FOCUSABLE,
  TEXT_ANCHOR_END,
  VIEW,
  type GroupCollapseText,
  type NodeKind,
} from './constants.js';
import {
  hiddenColumnsLabel,
  type BlockModel,
  type EdgeModel,
  type EnumModel,
  type GroupedLinkModel,
  type GroupModel,
  type LineageModel,
  type SceneModel,
  type TableModel,
} from './scene-model.js';
import type { SnapGuide } from './scene-types.js';
import type { Rect, Size, WorldPoint } from './scene-types.js';
import { DIAGRAM_STYLESHEET } from './styles.js';
import { rectsIntersect, type Viewport } from './viewport.js';

type Attrs = Record<string, string | number>;

/** Elemento desenhado + sua caixa em coordenadas de mundo (para o culling). */
interface Item {
  el: SVGElement;
  rect: Rect;
  hidden: boolean;
}

export interface VisibilityCount {
  total: number;
  visible: number;
}

/** Alvo destacado de uma relação em arraste: a linha da coluna ou, sem coluna, o cartão inteiro. */
export interface LinkTarget {
  table: string;
  column?: string;
}

export interface RendererOptions {
  /** Alças de coluna e botão "+" (só na tela; a exportação de imagem desenha sem eles). */
  interactive?: boolean;
}

export interface RenderStats {
  tables: VisibilityCount;
  enums: VisibilityCount;
  edges: VisibilityCount;
  groups: VisibilityCount;
}

const translate = (x: number, y: number): string => `translate(${x}, ${y})`;

/**
 * Desenha a cena em SVG. Só desenha: não conhece o host, o protocolo nem seleção.
 * Cores vêm de classes CSS que usam `--dbm-*` (`styles.ts`); só cores de dados (cabeçalho, grupo)
 * entram como atributos. Métricas vêm do modelo (`layout_metrics()` do núcleo).
 */
export class SceneRenderer {
  readonly svg: SVGSVGElement;
  private readonly world: SVGGElement;
  private readonly groupLayer: SVGGElement;
  private readonly edgeLayer: SVGGElement;
  /** Ligações agrupadas (bloco ↔ tabela/bloco), logo acima das arestas comuns. */
  private readonly groupedLinkLayer: SVGGElement;
  private readonly lineageLayer: SVGGElement;
  private readonly nodeLayer: SVGGElement;
  /** Linha-fantasma e retângulo de seleção (por cima de tudo, sem eventos de ponteiro). */
  private readonly overlayLayer: SVGGElement;
  private readonly interactive: boolean;
  private rows = new Map<string, SVGElement>();
  private linkTarget: SVGElement | undefined;
  private readonly gridPattern: SVGElement;
  private readonly gridDot: SVGElement;

  private groups: Item[] = [];
  private edges: Item[] = [];
  private tables: Item[] = [];
  private enums: Item[] = [];
  private blocks: Item[] = [];
  private groupedLinks: Item[] = [];
  /** Elemento de cada ligação agrupada (sem `data-kind`: não é selecionável). */
  private linkIndex = new Map<string, SVGElement>();
  /** Textos do recolhimento no idioma da página. */
  private readonly collapseText: GroupCollapseText;
  private index = new Map<string, SVGElement>();
  private items = new Map<SVGElement, Item>();
  private lastView: { viewport: Viewport; size: Size } | undefined;

  constructor(
    private readonly doc: Document,
    { interactive = true }: RendererOptions = {}
  ) {
    this.interactive = interactive;
    this.collapseText = groupCollapseText(doc.documentElement?.lang);
    this.svg = this.make(SVG_TAG.SVG, {
      [ATTR.CLASS]: CLS.SVG,
      [ATTR.ROLE]: ROLE.GROUP,
      [ATTR.ARIA_LABEL]: LABEL.DIAGRAM,
    }) as SVGSVGElement;

    const style = this.make(SVG_TAG.STYLE);
    style.textContent = DIAGRAM_STYLESHEET;

    this.gridDot = this.make(SVG_TAG.CIRCLE, { [ATTR.CLASS]: CLS.GRID_DOT, [ATTR.R]: DRAW.GRID_DOT_R });
    this.gridPattern = this.make(SVG_TAG.PATTERN, {
      [ATTR.ID]: GRID_PATTERN_ID,
      [ATTR.PATTERN_UNITS]: PATTERN_UNITS_USER_SPACE,
      [ATTR.WIDTH]: DRAW.GRID_SIZE,
      [ATTR.HEIGHT]: DRAW.GRID_SIZE,
    });
    this.gridPattern.appendChild(this.gridDot);
    const defs = this.make(SVG_TAG.DEFS);
    defs.appendChild(this.gridPattern);

    const gridFill = this.make(SVG_TAG.RECT, {
      [ATTR.CLASS]: CLS.GRID,
      [ATTR.WIDTH]: SIZE_FULL,
      [ATTR.HEIGHT]: SIZE_FULL,
      [ATTR.FILL]: GRID_PATTERN_REF,
    });

    this.groupLayer = this.make(SVG_TAG.G) as SVGGElement;
    this.edgeLayer = this.make(SVG_TAG.G) as SVGGElement;
    this.groupedLinkLayer = this.make(SVG_TAG.G) as SVGGElement;
    this.lineageLayer = this.make(SVG_TAG.G) as SVGGElement;
    this.nodeLayer = this.make(SVG_TAG.G) as SVGGElement;
    this.overlayLayer = this.make(SVG_TAG.G, { [ATTR.CLASS]: CLS.OVERLAY }) as SVGGElement;
    this.world = this.make(SVG_TAG.G, { [ATTR.CLASS]: CLS.WORLD }) as SVGGElement;
    this.world.append(this.groupLayer, this.edgeLayer, this.groupedLinkLayer, this.lineageLayer, this.nodeLayer, this.overlayLayer);

    this.svg.append(style, defs, gridFill, this.world);
  }

  /** Contagem de elementos (total e visíveis após o último culling). */
  get stats(): RenderStats {
    const count = (items: Item[]): VisibilityCount => ({
      total: items.length,
      visible: items.reduce((n, i) => n + (i.hidden ? 0 : 1), 0),
    });
    return { tables: count(this.tables), enums: count(this.enums), edges: count(this.edges), groups: count(this.groups) };
  }

  /** Localiza o elemento de um cartão/grupo/relação (para foco, seleção e revelar). */
  elementFor(kind: NodeKind, id: string): SVGElement | undefined {
    return this.index.get(this.key(kind, id));
  }

  /** Liga/desliga uma classe CSS num elemento já desenhado (seleção, modo foco). */
  toggleClass(kind: NodeKind, id: string, cls: string, on: boolean): void {
    this.elementFor(kind, id)?.classList.toggle(cls, on);
  }

  /** Liga/desliga uma classe numa ligação agrupada (modo foco). */
  toggleLinkClass(id: string, cls: string, on: boolean): void {
    this.linkIndex.get(id)?.classList.toggle(cls, on);
  }

  /** Linha da coluna `column` no cartão da tabela `table`. */
  rowFor(table: string, column: string): SVGElement | undefined {
    return this.rows.get(this.key(NODE_KIND.TABLE, `${table}\u0000${column}`));
  }

  /** Linha-fantasma da relação em arraste: contínua sobre alvo válido, tracejada fora dele. */
  showLinkGhost(from: WorldPoint, to: WorldPoint, valid: boolean): void {
    const line = this.make(SVG_TAG.LINE, {
      [ATTR.CLASS]: valid ? `${CLS.LINK_GHOST} ${CLS.LINK_VALID}` : CLS.LINK_GHOST,
      [ATTR.X1]: from.x,
      [ATTR.Y1]: from.y,
      [ATTR.X2]: to.x,
      [ATTR.Y2]: to.y,
    });
    this.overlayLayer.replaceChildren(line);
  }

  /** Retângulo de seleção (mundo). */
  showMarquee(rect: Rect): void {
    const box = this.make(SVG_TAG.RECT, {
      [ATTR.CLASS]: CLS.MARQUEE,
      [ATTR.X]: rect.x,
      [ATTR.Y]: rect.y,
      [ATTR.WIDTH]: rect.w,
      [ATTR.HEIGHT]: rect.h,
    });
    this.overlayLayer.replaceChildren(box);
  }

  /** Linhas-guia temporárias de alinhamento durante o arrasto de cartões. */
  showSnapGuides(guides: readonly SnapGuide[]): void {
    const lines = guides.map((guide) =>
      this.make(SVG_TAG.LINE, {
        [ATTR.CLASS]: CLS.SNAP_GUIDE,
        [ATTR.X1]: guide.axis === SNAP_AXIS.VERTICAL ? guide.coord : guide.start,
        [ATTR.Y1]: guide.axis === SNAP_AXIS.VERTICAL ? guide.start : guide.coord,
        [ATTR.X2]: guide.axis === SNAP_AXIS.VERTICAL ? guide.coord : guide.end,
        [ATTR.Y2]: guide.axis === SNAP_AXIS.VERTICAL ? guide.end : guide.coord,
      }),
    );
    this.overlayLayer.replaceChildren(...lines);
  }

  /** Some com a linha-fantasma, o retângulo e o destaque do alvo. */
  clearOverlay(): void {
    this.overlayLayer.replaceChildren();
    this.setLinkTarget(undefined);
  }

  /** Destaca a coluna (ou o cartão) sob o cursor durante o arraste de relação. */
  setLinkTarget(target: LinkTarget | undefined): void {
    const el = target
      ? target.column !== undefined
        ? this.rowFor(target.table, target.column)
        : this.elementFor(NODE_KIND.TABLE, target.table)
      : undefined;
    if (el === this.linkTarget) return;
    this.linkTarget?.classList.remove(CLS.LINK_TARGET);
    el?.classList.add(CLS.LINK_TARGET);
    this.linkTarget = el;
  }

  /**
   * Move um cartão sem redesenhar a cena (arrasto). Atualiza a caixa usada no culling; grupos e rotas
   * são refeitos por `replaceEdges` e no redesenho do fim do arrasto.
   */
  moveNode(kind: NodeKind, id: string, x: number, y: number): void {
    const el = this.elementFor(kind, id);
    if (!el) return;
    el.setAttribute(ATTR.TRANSFORM, translate(x, y));
    const item = this.items.get(el);
    if (item) item.rect = { ...item.rect, x, y };
  }

  /** Troca só as arestas (arrasto: rotas novas a cada quadro, sem tocar nos cartões). */
  replaceEdges(edges: readonly EdgeModel[]): void {
    for (const item of this.edges) {
      const key = this.key(NODE_KIND.EDGE, item.el.getAttribute(DATA.NAME) ?? '');
      this.index.delete(key);
      this.items.delete(item.el);
    }
    this.edges = [];
    const els = edges.map((e) => this.drawEdge(e));
    this.edgeLayer.replaceChildren(...els);
    if (this.lastView) this.applyViewport(this.lastView.viewport, this.lastView.size);
  }

  /** Troca só as ligações agrupadas (arrasto do bloco ou de uma tabela ligada a ele). */
  replaceGroupedLinks(links: readonly GroupedLinkModel[]): void {
    for (const item of this.groupedLinks) this.items.delete(item.el);
    this.groupedLinks = [];
    this.linkIndex.clear();
    this.groupedLinkLayer.replaceChildren(...links.map((l) => this.drawGroupedLink(l)));
    if (this.lastView) this.applyViewport(this.lastView.viewport, this.lastView.size);
  }

  /** Troca só as arestas de linhagem (arrasto e redesenho). */
  replaceLineage(lineage: readonly LineageModel[]): void {
    this.lineageLayer.replaceChildren(...lineage.map((e) => this.drawLineage(e)));
  }

  /** Redesenha a cena inteira. Mantém o foco no mesmo cartão e reaplica o último viewport. */
  render(model: SceneModel): void {
    const focused = this.focusedNode();

    this.groups = [];
    this.edges = [];
    this.tables = [];
    this.enums = [];
    this.blocks = [];
    this.index.clear();
    this.items.clear();
    this.rows.clear();
    this.linkTarget = undefined;

    const groupEls = model.groups.map((g) => this.drawGroup(g));
    const edgeEls = model.edges.map((e) => this.drawEdge(e));
    const nodeEls = [
      ...model.tables.map((t) => this.drawTable(t, model)),
      ...model.enums.map((e) => this.drawEnum(e, model)),
      ...model.blocks.map((b) => this.drawBlock(b)),
    ];
    this.groupLayer.replaceChildren(...groupEls);
    this.edgeLayer.replaceChildren(...edgeEls);
    this.replaceGroupedLinks(model.groupedLinks);
    this.replaceLineage(model.lineage);
    this.nodeLayer.replaceChildren(...nodeEls);

    if (this.lastView) this.applyViewport(this.lastView.viewport, this.lastView.size);
    if (focused) this.elementFor(focused.kind, focused.id)?.focus();
  }

  /** Aplica pan/zoom ao grupo raiz e faz o culling por viewport. */
  applyViewport(viewport: Viewport, size: Size): void {
    this.lastView = { viewport, size };
    this.world.style.transform = viewport.cssTransform();

    const tile = DRAW.GRID_SIZE * viewport.zoom;
    this.gridPattern.setAttribute(ATTR.X, String(viewport.panX));
    this.gridPattern.setAttribute(ATTR.Y, String(viewport.panY));
    this.gridPattern.setAttribute(ATTR.WIDTH, String(tile));
    this.gridPattern.setAttribute(ATTR.HEIGHT, String(tile));
    this.gridDot.setAttribute(ATTR.CX, String(tile / 2));
    this.gridDot.setAttribute(ATTR.CY, String(tile / 2));

    const visible = viewport.visibleRect(size, VIEW.CULL_MARGIN_PX);
    for (const items of [this.groups, this.edges, this.tables, this.enums, this.blocks, this.groupedLinks]) this.cull(items, visible);
  }

  private cull(items: Item[], visible: Rect): void {
    for (const item of items) {
      const hide = !rectsIntersect(item.rect, visible);
      if (hide === item.hidden) continue;
      item.hidden = hide;
      item.el.style.display = hide ? CSS_DISPLAY_NONE : CSS_DISPLAY_SHOWN;
    }
  }

  private track(items: Item[], el: SVGElement, rect: Rect, kind: NodeKind, id: string): SVGElement {
    const item: Item = { el, rect, hidden: false };
    items.push(item);
    this.items.set(el, item);
    this.index.set(this.key(kind, id), el);
    return el;
  }

  private key(kind: NodeKind, id: string): string {
    return `${kind}\u0000${id}`;
  }

  private focusedNode(): { kind: NodeKind; id: string } | undefined {
    const active = this.doc.activeElement;
    if (!active || !this.svg.contains(active)) return undefined;
    const kind = active.getAttribute(DATA.KIND) as NodeKind | null;
    const id = active.getAttribute(DATA.NAME);
    return kind && id !== null ? { kind, id } : undefined;
  }

  // --- desenho ---------------------------------------------------------------------------------

  private drawGroup(g: GroupModel): SVGElement {
    const box = this.make(SVG_TAG.RECT, {
      [ATTR.CLASS]: CLS.GROUP_BOX,
      [ATTR.WIDTH]: g.w,
      [ATTR.HEIGHT]: g.h,
      [ATTR.RX]: DRAW.GROUP_RADIUS,
      [ATTR.FILL]: g.color,
      [ATTR.FILL_OPACITY]: DRAW.GROUP_FILL_OPACITY,
      [ATTR.STROKE]: g.color,
      [ATTR.STROKE_OPACITY]: DRAW.GROUP_STROKE_OPACITY,
    });
    const label = this.text(CLS.GROUP_LABEL, g.id, DRAW.GROUP_LABEL_X, DRAW.GROUP_LABEL_Y);
    label.setAttribute(ATTR.FILL, g.color);
    const el = this.make(SVG_TAG.G, {
      [ATTR.CLASS]: CLS.GROUP,
      [ATTR.TRANSFORM]: translate(g.x, g.y),
      [ATTR.ROLE]: ROLE.GROUP,
      [ATTR.ARIA_LABEL]: g.label,
      [DATA.KIND]: NODE_KIND.GROUP,
      [DATA.NAME]: g.id,
    });
    el.append(box, label);
    if (this.interactive) el.append(this.drawGroupToggle(g.id, g.w - DRAW.GROUP_TOGGLE_INSET, DRAW.GROUP_LABEL_Y, true));
    return this.track(this.groups, el, g, NODE_KIND.GROUP, g.id);
  }

  /** Bloco do grupo recolhido: nome, cor, "N tabelas" e o botão de expandir. Recebe foco (Enter expande). */
  private drawBlock(b: BlockModel): SVGElement {
    const el = this.make(SVG_TAG.G, {
      [ATTR.CLASS]: CLS.BLOCK,
      [ATTR.TRANSFORM]: translate(b.x, b.y),
      [ATTR.ROLE]: ROLE.GROUP,
      [ATTR.TABINDEX]: TABINDEX_FOCUSABLE,
      [ATTR.ARIA_LABEL]: this.collapseText.blockLabel(b.id, b.count),
      [DATA.KIND]: NODE_KIND.BLOCK,
      [DATA.NAME]: b.id,
    });
    const body = this.make(SVG_TAG.RECT, {
      [ATTR.CLASS]: CLS.BLOCK_BODY,
      [ATTR.WIDTH]: b.w,
      [ATTR.HEIGHT]: b.h,
      [ATTR.RX]: DRAW.BLOCK_RADIUS,
      [ATTR.FILL]: b.color,
      [ATTR.FILL_OPACITY]: DRAW.BLOCK_FILL_OPACITY,
      [ATTR.STROKE]: b.color,
      [ATTR.STROKE_OPACITY]: DRAW.BLOCK_STROKE_OPACITY,
    });
    const stripe = this.make(SVG_TAG.RECT, {
      [ATTR.CLASS]: CLS.CARD_STRIPE,
      [ATTR.X]: DRAW.CARD_PAD_X,
      [ATTR.Y]: DRAW.BLOCK_TITLE_Y - DRAW.STRIPE_H / 2,
      [ATTR.WIDTH]: DRAW.STRIPE_W,
      [ATTR.HEIGHT]: DRAW.STRIPE_H,
      [ATTR.RX]: DRAW.STRIPE_RADIUS,
      [ATTR.FILL]: b.color,
    });
    const titleX = DRAW.CARD_PAD_X + DRAW.STRIPE_W + DRAW.STRIPE_GAP;
    el.append(
      body,
      stripe,
      this.text(CLS.BLOCK_TITLE, b.id, titleX, DRAW.BLOCK_TITLE_Y),
      this.text(CLS.BLOCK_COUNT, this.collapseText.tables(b.count), DRAW.CARD_PAD_X, b.h - DRAW.BLOCK_COUNT_FROM_BOTTOM)
    );
    if (this.interactive) el.append(this.drawGroupToggle(b.id, b.w - DRAW.GROUP_TOGGLE_INSET, DRAW.BLOCK_TITLE_Y, false));
    return this.track(this.blocks, el, b, NODE_KIND.BLOCK, b.id);
  }

  /** Botão redondo de recolher (seta para cima) ou expandir (seta para baixo). Só na tela. */
  private drawGroupToggle(group: string, x: number, y: number, collapse: boolean): SVGElement {
    const arm = DRAW.GROUP_TOGGLE_ARM;
    const tip = collapse ? -arm / 2 : arm / 2;
    const g = this.make(SVG_TAG.G, {
      [ATTR.CLASS]: CLS.GROUP_TOGGLE,
      [ATTR.TRANSFORM]: translate(x, y),
      [ATTR.ROLE]: ROLE.BUTTON,
      [ATTR.ARIA_LABEL]: collapse ? this.collapseText.COLLAPSE : this.collapseText.EXPAND,
      [DATA.GROUP_TOGGLE]: group,
    });
    const title = this.make(SVG_TAG.TITLE);
    title.textContent = collapse ? this.collapseText.COLLAPSE : this.collapseText.EXPAND;
    g.append(
      title,
      this.make(SVG_TAG.CIRCLE, { [ATTR.R]: DRAW.GROUP_TOGGLE_R }),
      this.make(SVG_TAG.PATH, { [ATTR.CLASS]: CLS.GROUP_TOGGLE_ICON, [ATTR.D]: `M ${-arm} ${-tip} L 0 ${tip} L ${arm} ${-tip}` })
    );
    return g;
  }

  /** Ligação agrupada: uma linha só, com selo de contador a partir de 2 relações. Sem seleção. */
  private drawGroupedLink(l: GroupedLinkModel): SVGElement {
    const el = this.make(SVG_TAG.G, {
      [ATTR.CLASS]: CLS.GROUPED_LINK,
      [ATTR.ROLE]: ROLE.IMG,
      [ATTR.ARIA_LABEL]: this.collapseText.linkLabel(l.count),
    });
    const path = this.make(SVG_TAG.PATH, { [ATTR.D]: l.path });
    if (l.color) path.style.stroke = l.color;
    el.append(path);
    if (l.ends) {
      el.append(
        this.text(CLS.EDGE_LABEL, l.ends.startLabel, l.ends.startPos.x, l.ends.startPos.y),
        this.text(CLS.EDGE_LABEL, l.ends.endLabel, l.ends.endPos.x, l.ends.endPos.y)
      );
    }
    if (l.count >= DRAW.LINK_COUNTER_MIN) {
      const label = String(l.count);
      const w = 2 * DRAW.LINK_COUNTER_PAD_X + label.length * DRAW.LINK_COUNTER_CHAR_W;
      const h = DRAW.LINK_COUNTER_H;
      const badge = this.make(SVG_TAG.G, { [ATTR.CLASS]: CLS.LINK_COUNTER, [ATTR.TRANSFORM]: translate(l.counterPos.x, l.counterPos.y) });
      badge.append(
        this.make(SVG_TAG.RECT, { [ATTR.X]: -w / 2, [ATTR.Y]: -h / 2, [ATTR.WIDTH]: w, [ATTR.HEIGHT]: h, [ATTR.RX]: h / 2 }),
        this.text(CLS.LINK_COUNTER_TEXT, label, 0, 0)
      );
      el.append(badge);
    }
    const item: Item = { el, rect: l.bounds, hidden: false };
    this.groupedLinks.push(item);
    this.items.set(el, item);
    this.linkIndex.set(l.id, el);
    return el;
  }

  private drawEdge(e: EdgeModel): SVGElement {
    const path = this.make(SVG_TAG.PATH, { [ATTR.D]: e.path });
    const hit = this.make(SVG_TAG.PATH, { [ATTR.CLASS]: CLS.EDGE_HIT, [ATTR.D]: e.path });
    const el = this.make(SVG_TAG.G, {
      [ATTR.CLASS]: CLS.EDGE,
      [ATTR.ROLE]: ROLE.IMG,
      [ATTR.ARIA_LABEL]: e.label,
      [DATA.KIND]: NODE_KIND.EDGE,
      [DATA.NAME]: e.id,
    });
    el.append(
      path,
      hit,
      this.text(CLS.EDGE_LABEL, e.startLabel, e.startLabelPos.x, e.startLabelPos.y),
      this.text(CLS.EDGE_LABEL, e.endLabel, e.endLabelPos.x, e.endLabelPos.y)
    );
    return this.track(this.edges, el, e.bounds, NODE_KIND.EDGE, e.id);
  }

  private drawLineage(e: LineageModel): SVGElement {
    const el = this.make(SVG_TAG.G, { [ATTR.CLASS]: CLS.LINEAGE, [ATTR.ROLE]: ROLE.IMG, [ATTR.ARIA_LABEL]: e.label });
    for (const d of [e.path, e.arrow]) {
      const path = this.make(SVG_TAG.PATH, { [ATTR.D]: d });
      if (e.color) path.style.stroke = e.color;
      el.append(path);
    }
    return el;
  }

  private drawTable(t: TableModel, model: SceneModel): SVGElement {
    const { metrics } = model;
    const el = this.card(CLS.CARD, NODE_KIND.TABLE, t, t.label);
    const rows = t.rows.map((r, i) => {
      const row = this.drawRow(i, model, r.name, r.type, r.pk ? MARK.PK : r.fk ? MARK.FK : '', t.w);
      row.setAttribute(DATA.COLUMN, r.name);
      this.rows.set(this.key(NODE_KIND.TABLE, `${t.id}\u0000${r.name}`), row);
      if (this.interactive) {
        // fundo transparente: o `:hover` da linha (que mostra a alça) vale na linha toda, não só no texto
        row.prepend(this.make(SVG_TAG.RECT, { [ATTR.CLASS]: CLS.ROW_HIT, [ATTR.WIDTH]: t.w, [ATTR.HEIGHT]: metrics.row_h }));
        row.append(this.drawPort(t.w, metrics.row_h / 2));
      }
      return row;
    });
    el.append(...this.cardChrome(t, t.name, String(t.count), t.color, metrics.header_h), ...rows);
    if (t.hidden > 0) {
      const tip = this.make(SVG_TAG.TITLE);
      tip.textContent = hiddenColumnsLabel(t.hidden);
      el.append(tip);
    }
    if (this.interactive) el.append(this.drawAddColumn(t));
    return this.track(this.tables, el, t, NODE_KIND.TABLE, t.id);
  }

  private drawEnum(e: EnumModel, model: SceneModel): SVGElement {
    const el = this.card(`${CLS.CARD} ${CLS.ENUM}`, NODE_KIND.ENUM, e, e.label);
    el.append(
      ...this.cardChrome(e, e.id, String(e.values.length), undefined, model.metrics.header_h),
      ...e.values.map((value, i) => this.drawRow(i, model, value, '', '', e.w))
    );
    return this.track(this.enums, el, e, NODE_KIND.ENUM, e.id);
  }

  /** `<g>` focável do cartão, já posicionado no mundo. */
  private card(cls: string, kind: NodeKind, node: Rect & { id: string }, label: string): SVGElement {
    return this.make(SVG_TAG.G, {
      [ATTR.CLASS]: cls,
      [ATTR.TRANSFORM]: translate(node.x, node.y),
      [ATTR.ROLE]: ROLE.GROUP,
      [ATTR.TABINDEX]: TABINDEX_FOCUSABLE,
      [ATTR.ARIA_LABEL]: label,
      [DATA.KIND]: kind,
      [DATA.NAME]: node.id,
    });
  }

  /** Corpo, barra vertical de cor à esquerda do título (Figma), contagem e separador do cabeçalho. */
  private cardChrome(node: Rect, title: string, count: string, color: string | undefined, headerH: number): SVGElement[] {
    const body = this.make(SVG_TAG.RECT, {
      [ATTR.CLASS]: CLS.CARD_BODY,
      [ATTR.WIDTH]: node.w,
      [ATTR.HEIGHT]: node.h,
      [ATTR.RX]: DRAW.CARD_RADIUS,
    });
    const out = [body];
    if (color) {
      out.push(
        this.make(SVG_TAG.RECT, {
          [ATTR.CLASS]: CLS.CARD_STRIPE,
          [ATTR.X]: DRAW.CARD_PAD_X,
          [ATTR.Y]: (headerH - DRAW.STRIPE_H) / 2,
          [ATTR.WIDTH]: DRAW.STRIPE_W,
          [ATTR.HEIGHT]: DRAW.STRIPE_H,
          [ATTR.RX]: DRAW.STRIPE_RADIUS,
          [ATTR.FILL]: color,
        })
      );
    }
    const titleX = color ? DRAW.CARD_PAD_X + DRAW.STRIPE_W + DRAW.STRIPE_GAP : DRAW.CARD_PAD_X;
    out.push(
      this.text(CLS.CARD_TITLE, title, titleX, headerH / 2),
      this.text(CLS.CARD_COUNT, count, node.w - DRAW.CARD_PAD_X, headerH / 2, TEXT_ANCHOR_END),
      this.make(SVG_TAG.PATH, { [ATTR.CLASS]: CLS.CARD_SEPARATOR, [ATTR.D]: `M 0 ${headerH} H ${node.w}` })
    );
    return out;
  }

  private drawRow(index: number, model: SceneModel, name: string, type: string, mark: string, width: number): SVGElement {
    const { row_h } = model.metrics;
    const row = this.make(SVG_TAG.G, {
      [ATTR.CLASS]: CLS.ROW,
      [ATTR.TRANSFORM]: translate(0, model.rowTop + index * row_h),
    });
    const mid = row_h / 2;
    row.append(
      this.drawMark(mark, DRAW.CARD_PAD_X, mid),
      this.text(CLS.ROW_NAME, name, DRAW.CARD_PAD_X + DRAW.MARK_W, mid),
      this.text(CLS.ROW_TYPE, type, width - DRAW.CARD_PAD_X, mid, TEXT_ANCHOR_END)
    );
    return row;
  }

  /** Alça na borda direita da linha: arrastar dela cria uma relação (Desktop: `Drag::Link`). */
  private drawPort(x: number, y: number): SVGElement {
    return this.make(SVG_TAG.CIRCLE, {
      [ATTR.CLASS]: CLS.PORT,
      [ATTR.CX]: x,
      [ATTR.CY]: y,
      [ATTR.R]: DRAW.PORT_R,
      [ATTR.ARIA_HIDDEN]: ARIA_TRUE,
      [DATA.PORT]: ARIA_TRUE,
    });
  }

  /** Botão "+" no pé do cartão (visível no hover/seleção): acrescenta uma coluna. */
  private drawAddColumn(t: TableModel): SVGElement {
    const arm = DRAW.ADD_COLUMN_ARM;
    const g = this.make(SVG_TAG.G, {
      [ATTR.CLASS]: CLS.ADD_COLUMN,
      [ATTR.TRANSFORM]: translate(t.w / 2, t.h),
      [ATTR.ROLE]: ROLE.BUTTON,
      [ATTR.ARIA_LABEL]: LABEL.ADD_COLUMN,
      [DATA.ADD_COLUMN]: t.id,
    });
    g.append(
      this.make(SVG_TAG.CIRCLE, { [ATTR.R]: DRAW.ADD_COLUMN_R }),
      this.make(SVG_TAG.PATH, { [ATTR.CLASS]: CLS.ADD_COLUMN_ICON, [ATTR.D]: `M ${-arm} 0 H ${arm} M 0 ${-arm} V ${arm}` })
    );
    return g;
  }

  /** Ícone vetorial 12×12 de PK (chave) ou FK (elo), fiel ao protótipo Figma. */
  private drawMark(mark: string, x: number, midY: number): SVGElement {
    const g = this.make(SVG_TAG.G, {
      [ATTR.CLASS]: CLS.ROW_MARK,
      [ATTR.TRANSFORM]: translate(x, midY - DRAW.ICON_SIZE / 2),
    });
    if (mark === MARK.PK || mark === MARK.FK) {
      const iconCls = mark === MARK.PK ? CLS.ROW_MARK_PK : CLS.ROW_MARK_FK;
      const d = mark === MARK.PK ? COLUMN_ICON_PATH.PK : COLUMN_ICON_PATH.FK;
      const title = this.make(SVG_TAG.TITLE);
      title.textContent = mark;
      g.append(title, this.make(SVG_TAG.PATH, { [ATTR.CLASS]: iconCls, [ATTR.D]: d }));
    }
    return g;
  }

  private text(cls: string, content: string, x: number, y: number, anchor?: string): SVGElement {
    const attrs: Attrs = { [ATTR.CLASS]: cls, [ATTR.X]: x, [ATTR.Y]: y };
    if (anchor) attrs[ATTR.TEXT_ANCHOR] = anchor;
    const el = this.make(SVG_TAG.TEXT, attrs);
    el.textContent = content;
    return el;
  }

  private make(tag: string, attrs: Attrs = {}): SVGElement {
    const el = this.doc.createElementNS(SVG_NS, tag) as SVGElement;
    for (const [name, value] of Object.entries(attrs)) el.setAttribute(name, String(value));
    return el;
  }
}
