/**
 * Mundo do diagrama: cartões, grupos, arestas, fantasmas do diff, marquee, minimapa e legenda.
 */

import {
  DBML_2026_UI,
  DIFF_EDGE_WIDTH,
  DIFF_STATUS_COLOR_VAR,
  GROUP_BLOCK_STYLE,
  GROUP_BLOCK_TABLES_LABEL,
  GROUP_COLLAPSE_UI,
  LINK_DRAG_UI,
  MINIMAP_GHOST_DASH,
  SNAP_AXIS,
  SNAP_GUIDE_STYLE,
} from '../constants';
import {
  edgeKey,
  qualifiedEndpointTable,
  qualifiedTableName,
  type Column,
  type EnumVisual,
  type GroupBlock,
  type GroupedLink,
  type NodeRef,
  type RoutedEdge,
  type SceneGeometry,
  type TableVisual,
} from '../types';
import { blockInFocus, hiddenGroupOf } from '../group-collapse';
import { CARD_W, HEADER_H, ROW_H, getGlass, hexWithAlpha } from '../glass';
import { cardHeightOf, hiddenColumns, visibleColumns } from '../card-detail';
import { MINIMAP_H, MINIMAP_PAD, MINIMAP_W, computeMinimapTransform, worldToMap } from '../minimap';
import { effectiveMinimap } from '../view-defaults';
import { t, t as translate } from '../i18n';
import { curvedEdge, edgeDrawing } from '../edge-path';
import { MOTION, cssQ } from '../motion';
import { canvasGridStep, canvasGroups } from '../scene-style';
import { extendBounds, removedEdges, diffCardHeight } from '../diff/layout';
import {
  columnDiffTitle,
  diffMark,
  diffStatusClass,
  diffStatusLabel,
  renderEnumGhostValues,
  renderGhostEdges,
  renderGhostEnum,
  renderGhostRows,
  renderGhostTable,
} from '../diff/render';
import type { DiffView, TableDiff } from '../diff/model';
import { esc, ICON } from './shared';
import type { Pt } from './state';
import { WorkbenchPart } from './part';

type Glass = ReturnType<typeof getGlass>;

/** Opacidade do que fica fora do subgrafo no modo Foco. */
const FOCUS_DIM = 0.18;

/** Cardinalidade nas pontas de uma relação (igual a `scene.rs`: `N`/`1`). */
const REF_LABELS: Record<import('../types').RefKind, [string, string]> = {
  ManyToOne: ['N', '1'],
  OneToMany: ['1', 'N'],
  OneToOne: ['1', '1'],
  ManyToMany: ['N', 'N'],
};

/** Dados de um render do mundo, compartilhados pelos construtores de marcação. */
interface WorldPass {
  sc: SceneGeometry;
  g: Glass;
  dark: boolean;
  sel: Set<string>;
  focusSub: { tables: Set<string>; edges: Set<string> } | null;
  dv: DiffView | null;
  ghostPos: Record<string, Pt>;
}

export class WorldView extends WorkbenchPart {
  tint(name: string): string | null {
    return this.s.scene?.tables.find((t) => t.name === name)?.tint || null;
  }

  renderWorld(): void {
    const sc = this.s.scene;
    const w = this.s.els['world'];
    this.ctx.render.applyCamera();
    const g = getGlass(this.s.prefs.mode, 1, this.s.prefs.translucent);
    this.applySurfaceStyle(g);
    if (!sc) {
      w.innerHTML = '';
      return;
    }
    const dv = this.s.diff.status === 'ready' ? this.s.diff.view : null;
    const pass: WorldPass = {
      sc,
      g,
      dark: this.s.prefs.mode === 'dark',
      sel: new Set(this.s.selection),
      focusSub: this.ctx.canvas.focusSubgraph(),
      dv,
      ghostPos: dv ? this.ctx.diffs.ghostLayout(dv) : {},
    };
    const lineageSvg = this.s.extraLayout.show_lineage !== false
      ? (sc.lineage_edges || []).map((le) => this.lineageEdgeSvg(le)).join('')
      : '';
    let svg = sc.edges.map((e) => this.edgeSvg(pass, e)).join('') + lineageSvg + this.groupedLinksSvg(pass) + this.linkDraftSvg(g) + this.snapGuidesSvg(g);
    if (dv) svg = renderGhostEdges(removedEdges(dv, this.s.schema.tables, this.s.positions, pass.ghostPos)) + svg;
    let html = `<svg class="edges" aria-hidden="true">${svg}</svg>`;
    html += this.groupsHtml(pass);
    for (const block of sc.blocks ?? []) html += this.blockHtml(pass, block);
    // cartões (as tabelas escondidas em blocos não são desenhadas)
    const order = [...sc.tables].sort((a, b) => Number(a.name === this.s.top) - Number(b.name === this.s.top));
    for (const tv of order) html += this.tableCardHtml(pass, tv);
    for (const ev of sc.enums || []) html += this.enumCardHtml(pass, ev);
    if (dv) html += this.removedGhostsHtml(dv, pass.ghostPos);
    this.commitWorld(w, html);
  }

  /** Grade de pontos adaptativa (24px no zoom 100%) e cursor da ação em curso. */
  private applySurfaceStyle(g: Glass): void {
    const step = canvasGridStep(this.s.zoom);
    const s = this.s.els['surface'];
    s.style.backgroundImage = `radial-gradient(${g.grid} 1px, transparent 1.2px)`;
    s.style.backgroundSize = `${step}px ${step}px`;
    // cursor da ação em curso: vale sobre cartões e linhas também (CSS `data-cursor`)
    const k = this.s.drag?.kind;
    const cur = k === 'marquee' || k === 'link' ? 'crosshair'
      : k ? 'grabbing'
      : this.s.tool === 'hand' || this.s.space ? 'grab' : '';
    if (cur) this.s.wb.dataset.cursor = cur; else delete this.s.wb.dataset.cursor;
    if (k) this.s.wb.dataset.drag = k; else delete this.s.wb.dataset.drag;
    s.style.cursor = 'default';
  }

  private edgeSvg(pass: WorldPass, e: RoutedEdge): string {
    const { g, sel, focusSub, dv } = pass;
    const ek = edgeKey(e);
    const sr = this.s.selectedRef;
    const isSelRef = !!sr && sr.from_table === e.from_table && sr.from_col === e.from_col && sr.to_table === e.to_table && sr.to_col === e.to_col;
    const lit = isSelRef || sel.has(e.from_table) || sel.has(e.to_table);
    const dim = focusSub && !focusSub.edges.has(ek) ? FOCUS_DIM : 1;
    const refDiff = dv?.refs.get(ek);
    const col = refDiff && refDiff.status !== 'removed' ? DIFF_STATUS_COLOR_VAR[refDiff.status] : lit ? g.accent : g.relStroke;
    const a = this.s.positions[e.from_table], b = this.s.positions[e.to_table];
    if (!a || !b) return '';
    const style = this.s.edges[ek];
    const curve = curvedEdge(a.x, e.ay, b.x, e.by, style);
    const drawn = edgeDrawing(e, curve, style);
    const d = drawn.path;
    const lab = lit ? g.accent : g.textFaint;
    let svg = '';
    if (dim < 1) svg += `<g opacity="${dim}">`;
    if (lit) svg += `<path class="halo" d="${d}" fill="none" stroke="${g.accent}" stroke-opacity="0.16" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"/>`;
    svg += `<path class="edge" data-ek="${esc(ek)}" d="${d}" fill="none" stroke="${col}" stroke-width="${refDiff ? DIFF_EDGE_WIDTH : lit ? 1.8 : 1.4}" stroke-linejoin="round"/>`;
    svg += `<path class="edge-hit" d="${d}" fill="none" stroke="transparent" stroke-width="${12 / this.s.zoom}" data-edge="1" data-from-table="${esc(e.from_table)}" data-from-col="${esc(e.from_col)}" data-to-table="${esc(e.to_table)}" data-to-col="${esc(e.to_col)}"/>`;
    if (isSelRef) svg += `<circle class="edge-handle" data-edge-handle="1" cx="${drawn.midpoint.x}" cy="${drawn.midpoint.y}" r="${4 / this.s.zoom}" fill="${g.accent}" stroke="${g.card}" stroke-width="${1 / this.s.zoom}"/>`;
    svg += `<circle cx="${curve.x1}" cy="${e.ay}" r="3" fill="${col}"/><circle cx="${curve.x2}" cy="${e.by}" r="3.5" fill="${g.card}" stroke="${col}" stroke-width="1.5"/>`;
    const lf = `font-family="Geist Mono, monospace" font-size="10" font-weight="500" fill="${lab}"`;
    svg += `<text text-anchor="middle" x="${curve.x1 + Math.sign(curve.d1) * 11}" y="${e.ay - 6}" ${lf}>${e.start_label}</text>`;
    svg += `<text text-anchor="middle" x="${curve.x2 + Math.sign(curve.d2) * 11}" y="${e.by - 6}" ${lf}>${e.end_label}</text>`;
    if (dim < 1) svg += '</g>';
    return svg;
  }

  /** Aresta tracejada de linhagem (`Dep`) com seta no destino (D10). */
  private lineageEdgeSvg(le: import('../types').RoutedLineageEdge): string {
    if (!le.svg_path) return '';
    const col = le.color || DBML_2026_UI.LINEAGE_DEFAULT_COLOR;
    const arr = DBML_2026_UI.LINEAGE_ARROW_SIZE;
    const ax1 = le.bx + le.sb * arr;
    const ay1 = le.by - arr * 0.6;
    const ay2 = le.by + arr * 0.6;
    const tip = `<path d="M ${ax1} ${ay1} L ${le.bx} ${le.by} L ${ax1} ${ay2}" fill="none" stroke="${esc(col)}" stroke-width="${DBML_2026_UI.LINEAGE_STROKE_WIDTH}" stroke-linecap="round" stroke-linejoin="round"/>`;
    return `<g class="lineage-edge"><path d="${le.svg_path}" fill="none" stroke="${esc(col)}" stroke-width="${DBML_2026_UI.LINEAGE_STROKE_WIDTH}" stroke-dasharray="${DBML_2026_UI.LINEAGE_DASH}" stroke-linejoin="round"/>${tip}</g>`;
  }

  /** Linhas-guia temporárias de alinhamento durante o arrasto de cartões. */
  private snapGuidesSvg(g: Glass): string {
    if (!this.s.snapGuides.length) return '';
    const z = Math.max(SNAP_GUIDE_STYLE.MIN_ZOOM, this.s.zoom);
    const sw = (SNAP_GUIDE_STYLE.STROKE_PX / z).toFixed(2);
    const dash = `${(SNAP_GUIDE_STYLE.DASH_ON_PX / z).toFixed(2)} ${(SNAP_GUIDE_STYLE.DASH_OFF_PX / z).toFixed(2)}`;
    return this.s.snapGuides
      .map((guide) =>
        guide.axis === SNAP_AXIS.VERTICAL
          ? `<line class="snap-guide" x1="${guide.coord}" y1="${guide.start}" x2="${guide.coord}" y2="${guide.end}" stroke="${g.accent}" stroke-width="${sw}" stroke-dasharray="${dash}"/>`
          : `<line class="snap-guide" x1="${guide.start}" y1="${guide.coord}" x2="${guide.end}" y2="${guide.coord}" stroke="${g.accent}" stroke-width="${sw}" stroke-dasharray="${dash}"/>`,
      )
      .join('');
  }

  /** Relação sendo puxada de uma coluna até o cursor. */
  private linkDraftSvg(g: Glass): string {
    if (this.s.drag?.kind !== 'link') return '';
    const d = this.s.drag;
    const p = this.s.positions[d.table];
    const t = this.s.schema.tables.find((x) => qualifiedTableName(x) === d.table);
    const visible = t ? visibleColumns(t.columns, this.ctx.canvas.visualOf(d.table)) : [];
    const i = visible.findIndex((c) => c.name === d.col);
    if (!p || !t) return '';
    // coluna escondida pelo nível de detalhe: a relação sai do cabeçalho
    const ay = i < 0 ? p.y + HEADER_H / 2 : p.y + HEADER_H + 4 + ROW_H * (i + 0.5);
    return `<path d="M ${p.x + CARD_W} ${ay} L ${d.now.x} ${d.now.y}" stroke="${g.accent}" stroke-width="2" stroke-dasharray="6 4" fill="none"/><circle cx="${d.now.x}" cy="${d.now.y}" r="5" fill="${g.accent}"/>`;
  }

  /** Molduras de grupo. */
  private groupsHtml({ sc, dark, focusSub }: WorldPass): string {
    let html = '';
    for (const gr of canvasGroups(sc.groups, this.s.schema, this.s.positions, sc.tables)) {
      const c = gr.color;
      const gDim = focusSub && !gr.tables.some((tb) => focusSub.tables.has(tb)) ? `opacity:${FOCUS_DIM};` : '';
      html += `<div class="group" role="group" aria-label="${esc(translate('Grupo {}', gr.name))}" style="${gDim}left:${gr.x}px;top:${gr.y}px;width:${gr.w}px;height:${gr.h}px;border-color:${hexWithAlpha(c, dark ? 0.18 : 0.22)};background:${hexWithAlpha(c, dark ? 0.06 : 0.07)}">
        <div class="gl" data-group="${esc(gr.name)}" style="color:${c}">${ICON('Layers', 13)}${esc(gr.name)}<span class="gpill" style="background:${hexWithAlpha(c, 0.14)}">${gr.count}</span>${this.groupToggleHtml(gr.name, true)}</div></div>`;
    }
    return html;
  }

  /** Botão de recolher (etiqueta do grupo) ou expandir (bloco); escondido no modo Comparar (D9). */
  private groupToggleHtml(group: string, collapse: boolean): string {
    if (this.s.diff.status !== 'off') return '';
    const label = esc(translate(collapse ? GROUP_COLLAPSE_UI.COLLAPSE_GROUP : GROUP_COLLAPSE_UI.EXPAND_GROUP, group));
    return `<button type="button" class="gtoggle" data-act="${GROUP_COLLAPSE_UI.ACT_TOGGLE}" data-group="${esc(group)}" aria-label="${label}" title="${label}">${ICON(collapse ? 'ChevronUp' : 'ChevronDown', GROUP_COLLAPSE_UI.BUTTON_ICON)}</button>`;
  }

  /** Bloco de grupo recolhido: nome, cor, "N tabelas" e botão de expandir; foco por teclado. */
  private blockHtml({ dark, focusSub }: WorldPass, b: GroupBlock): string {
    const c = b.color;
    const on = this.s.selectedBlocks.includes(b.group);
    const tables = translate(b.count === 1 ? GROUP_BLOCK_TABLES_LABEL.ONE : GROUP_BLOCK_TABLES_LABEL.MANY, b.count);
    const label = translate(GROUP_COLLAPSE_UI.BLOCK_LABEL, b.group, tables) + (on ? `, ${translate('selecionada')}` : '');
    const dim = focusSub && !blockInFocus(this.s.scene, b.group, focusSub.tables) ? `opacity:${FOCUS_DIM};` : '';
    const tint = dark ? GROUP_BLOCK_STYLE.TINT_ALPHA_DARK : GROUP_BLOCK_STYLE.TINT_ALPHA_LIGHT;
    return `<div class="gblock${on ? ' sel' : ''}" role="group" tabindex="0" aria-label="${esc(label)}" title="${esc(translate(GROUP_COLLAPSE_UI.BLOCK_HINT, b.group))}" data-block="${esc(b.group)}" style="${dim}left:${b.x}px;top:${b.y}px;width:${b.w}px;height:${b.h}px;border-color:${hexWithAlpha(c, GROUP_BLOCK_STYLE.BORDER_ALPHA)}">
        <div class="gb-tint" style="background:${hexWithAlpha(c, tint)}"></div>
        <div class="gb-head" style="color:${c}">${ICON('Layers', GROUP_BLOCK_STYLE.ICON_SIZE)}<span class="gb-name">${esc(b.group)}</span>${this.groupToggleHtml(b.group, false)}</div>
        <div class="gb-count">${esc(tables)}</div></div>`;
  }

  /** Nó visível de uma ponta de relação: o bloco, se a tabela estiver escondida. */
  private nodeOf(table: string): NodeRef {
    const group = hiddenGroupOf(this.s.scene, table);
    return group ? { kind: 'group_block', name: group } : { kind: 'table', name: table };
  }

  /** O nó está no subgrafo do modo Foco (bloco conta se alguma tabela contar). */
  private nodeInFocus(focusTables: Set<string>, node: NodeRef): boolean {
    return node.kind === 'table' ? focusTables.has(node.name) : blockInFocus(this.s.scene, node.name, focusTables);
  }

  /**
   * Ligações que tocam blocos (D5/D6): uma linha por par de nós, com contador a partir de 2
   * relações. Com uma só relação, mantém a cardinalidade. Não são selecionáveis nem editáveis.
   */
  private groupedLinksSvg({ sc, g, sel, focusSub }: WorldPass): string {
    const showLineage = this.s.extraLayout.show_lineage !== false;
    let svg = '';
    for (const link of sc.grouped_links ?? []) {
      if (!link.svg_path || (link.kind === 'lineage' && !showLineage)) continue;
      const touches = (n: NodeRef) => (n.kind === 'table' ? sel.has(n.name) : this.s.selectedBlocks.includes(n.name));
      const lit = link.kind === 'relation' && (touches(link.from) || touches(link.to));
      const dim = focusSub && !(this.nodeInFocus(focusSub.tables, link.from) && this.nodeInFocus(focusSub.tables, link.to)) ? FOCUS_DIM : 1;
      const col = link.kind === 'lineage' ? esc(link.color || DBML_2026_UI.LINEAGE_DEFAULT_COLOR) : lit ? g.accent : g.relStroke;
      const BLOCK = GROUP_BLOCK_STYLE;
      svg += `<g class="glink"${dim < 1 ? ` opacity="${dim}"` : ''}>`;
      svg += link.kind === 'lineage'
        ? `<path d="${esc(link.svg_path)}" fill="none" stroke="${col}" stroke-width="${DBML_2026_UI.LINEAGE_STROKE_WIDTH}" stroke-dasharray="${DBML_2026_UI.LINEAGE_DASH}" stroke-linejoin="round"/>`
        : `<path class="glink-path" d="${esc(link.svg_path)}" fill="none" stroke="${col}" stroke-width="${BLOCK.LINK_STROKE_WIDTH}" stroke-linejoin="round"/>`;
      svg += `<circle cx="${link.ax}" cy="${link.ay}" r="${BLOCK.LINK_DOT_RADIUS}" fill="${col}"/><circle cx="${link.bx}" cy="${link.by}" r="${BLOCK.LINK_DOT_RADIUS}" fill="${col}"/>`;
      if (link.count >= BLOCK.COUNTER_MIN) svg += this.linkCounterSvg(g, link, col);
      else if (link.kind === 'relation') svg += this.singleLinkLabelsSvg(g, link, lit);
      svg += '</g>';
    }
    return svg;
  }

  /** Selo com o número de relações agrupadas, no meio da rota. */
  private linkCounterSvg(g: Glass, link: GroupedLink, stroke: string): string {
    const BLOCK = GROUP_BLOCK_STYLE;
    const label = String(link.count);
    // largura aproximada pela fonte mono (o export mede com precisão)
    const w = label.length * BLOCK.COUNTER_FONT_SIZE * GROUP_COLLAPSE_UI.COUNTER_CHAR_W + BLOCK.COUNTER_PAD_W;
    const { x, y } = link.label_pos;
    const title = esc(translate(GROUP_COLLAPSE_UI.GROUPED_LINKS, link.count));
    return `<g class="glink-badge"><title>${title}</title><rect x="${x - w / 2}" y="${y - BLOCK.COUNTER_HEIGHT / 2}" width="${w}" height="${BLOCK.COUNTER_HEIGHT}" rx="${BLOCK.COUNTER_HEIGHT / 2}" fill="${g.card}" stroke="${stroke}" stroke-width="${BLOCK.COUNTER_STROKE_WIDTH}"/><text class="glink-count" text-anchor="middle" x="${x}" y="${y + BLOCK.COUNTER_BASELINE}" fill="${g.textMuted}">${label}</text></g>`;
  }

  /** Ligação com uma única relação: a cardinalidade da relação original nas duas pontas. */
  private singleLinkLabelsSvg(g: Glass, link: GroupedLink, lit: boolean): string {
    const same = (a: NodeRef, b: NodeRef) => a.kind === b.kind && a.name === b.name;
    let labels: [string, string] | null = null;
    for (const r of this.s.schema.refs) {
      const from = this.nodeOf(qualifiedEndpointTable(r.from)), to = this.nodeOf(qualifiedEndpointTable(r.to));
      const [start, end] = REF_LABELS[r.kind];
      if (same(from, link.from) && same(to, link.to)) labels = [start, end];
      else if (same(from, link.to) && same(to, link.from)) labels = [end, start];
      if (labels) break;
    }
    if (!labels) return '';
    const { CARD_LABEL_DX: dx, CARD_LABEL_DY: dy } = GROUP_COLLAPSE_UI;
    const lf = `font-family="Geist Mono, monospace" font-size="10" font-weight="500" fill="${lit ? g.accent : g.textFaint}"`;
    return `<text text-anchor="middle" x="${link.ax + link.sa * dx}" y="${link.ay - dy}" ${lf}>${labels[0]}</text><text text-anchor="middle" x="${link.bx + link.sb * dx}" y="${link.by - dy}" ${lf}>${labels[1]}</text>`;
  }

  private tableCardHtml(pass: WorldPass, tv: TableVisual): string {
    if (tv.collapsed_in) return '';
    const { g, sel, focusSub, dv } = pass;
    const t = this.s.schema.tables.find((x) => qualifiedTableName(x) === tv.name);
    const p = this.s.positions[tv.name];
    if (!t || !p) return '';
    const qname = tv.name;
    const tDim = focusSub && !focusSub.tables.has(qname) ? `opacity:${FOCUS_DIM};` : '';
    const tDiff = dv?.tables.get(qname);
    const idxCols = new Set<string>();
    for (const ix of t.indexes || []) {
      if (ix.pk) continue;
      for (const ic of ix.columns || []) {
        if (ic.kind === 'column') idxCols.add(ic.value);
      }
    }
    const fk = new Set(tv.fk_columns);
    const hidden = hiddenColumns(tv);
    const hiddenCount = dv ? 0 : t.columns.filter((c) => hidden.has(c.name)).length;
    const rows = (hiddenCount ? visibleColumns(t.columns, tv) : t.columns).map((c) => this.columnRowHtml(qname, c, !!c.fk || fk.has(c.name), idxCols.has(c.name), tDiff)).join('');
    const schemaBadge = t.schema ? `<span class="sch">${esc(t.schema)}</span>` : '';
    const tblNote = t.note?.trim();
    const tblNoteBadge = tblNote
      ? `<span class="note-ic" style="color:var(--muted);display:flex;flex:none;cursor:help" title="${esc(tblNote)}">${ICON('Info', 12)}</span>`
      : '';
    const recBadge =
      (t.record_count ?? 0) > 0
        ? `<span class="badge idx" title="${translate('Registros (Records)')}">${t.record_count === 1 ? translate('{} registro', 1) : translate('{} registros', t.record_count ?? 0)}</span>`
        : '';
    const hiddenNote = hiddenCount ? ` (${hiddenCount === 1 ? translate('+1 escondida') : translate('+{} escondidas', hiddenCount)})` : '';
    const hiddenTitle = hiddenCount ? (hiddenCount === 1 ? translate('+1 coluna') : translate('+{} colunas', hiddenCount)) : '';
    const cardLabel = translate(t.columns.length === 1 ? 'Tabela {}, 1 coluna' : 'Tabela {}, {} colunas', qname, t.columns.length) + hiddenNote + (tDiff ? `, ${diffStatusLabel(tDiff.status)}` : '') + (sel.has(qname) ? `, ${translate('selecionada')}` : '');
    return `<div class="card ${sel.has(qname) ? 'sel' : ''}${tDiff ? ` ${diffStatusClass(tDiff.status)}` : ''}" role="group" tabindex="0" aria-label="${esc(cardLabel)}" data-table="${esc(qname)}" style="${tDim}left:${p.x}px;top:${p.y}px;height:${dv ? diffCardHeight(t, dv) : cardHeightOf(t, tv)}px">
        <div class="head"><span style="color:${tv.tint || g.accent};display:flex">${ICON('Table2', 14)}</span>
        <div class="nm">${esc(t.name)}</div>${schemaBadge}${recBadge}${tblNoteBadge}<div class="cnt"${hiddenTitle ? ` title="${esc(hiddenTitle)}"` : ''}>${t.columns.length}</div></div>
        <div class="rows" role="list">${rows}${tDiff ? renderGhostRows(tDiff) : ''}</div>
        <div class="plus" data-addcol="${esc(qname)}" title="${translate("Adicionar coluna")}">${ICON('Plus', 14)}</div></div>`;
  }

  private columnRowHtml(qname: string, c: Column, isFk: boolean, hasIdx: boolean, tDiff: TableDiff | undefined): string {
    const isHi = this.s.highlightedColumn?.[0] === qname && this.s.highlightedColumn?.[1] === c.name;
    const drop = this.s.drag?.kind === 'link' ? this.s.drag.target : null;
    const linkCls = drop?.table === qname && drop.col === c.name ? ` ${LINK_DRAG_UI.TARGET_CLASS}` : '';
    const colNote = c.note?.trim();
    const noteBadge = colNote
      ? `<span class="note-ic" style="color:var(--muted);display:flex;flex:none;cursor:help" title="${esc(colNote)}">${ICON('Info', 11)}</span>`
      : '';
    const ic = c.pk
      ? `<span style="color:var(--accent)">${ICON('KeyRound', 12)}</span>`
      : isFk
        ? `<span style="color:var(--link)">${ICON('Link', 12)}</span>`
        : `<span style="color:var(--faint)">${ICON('Dot', 12)}</span>`;
    const badges = [
      c.origin ? `<span class="badge" title="${translate('Herdada de ~{}', c.origin)}">~${esc(c.origin)}</span>` : '',
      hasIdx ? `<span class="badge idx" title="${translate('Indexada')}">IDX</span>` : '',
      c.not_null ? '<span class="badge">NN</span>' : '',
      c.unique ? '<span class="badge">UQ</span>' : '',
    ].join('');
    const rowLabel = [`${c.name}: ${c.ty}`, c.pk ? translate('chave primária') : '', isFk ? translate('chave estrangeira') : '', c.not_null ? translate('obrigatória') : '', c.unique ? translate('única') : ''].filter(Boolean).join(', ');
    const cDiff = tDiff?.columns.get(c.name);
    const diffCls = cDiff ? ` ${diffStatusClass(cDiff.status)}` : '';
    const diffTitle = cDiff && columnDiffTitle(cDiff) ? ` title="${esc(columnDiffTitle(cDiff))}"` : '';
    const diffLabel = cDiff ? `, ${diffStatusLabel(cDiff.status)}` : '';
    return `<div class="row${diffCls}${linkCls}" role="listitem" aria-label="${esc(rowLabel + diffLabel)}"${diffTitle} data-col="${esc(c.name)}" data-table="${esc(qname)}"${isHi ? ' style="background:color-mix(in srgb, var(--accent) 14%, transparent)"' : ''}><div class="rail14">${ic}</div>
            <div class="cn ${c.pk ? 'pk' : ''}">${esc(c.name)}</div>${cDiff ? diffMark(cDiff.status) : ''}${noteBadge}${badges}<div class="ty">${esc(c.ty)}</div>
            <div class="port" data-port="1" data-table="${esc(qname)}" data-col="${esc(c.name)}"></div></div>`;
  }

  private enumCardHtml({ sel, focusSub, dv }: WorldPass, ev: EnumVisual): string {
    const p = this.s.positions[`enum:${ev.name}`] || { x: ev.x, y: ev.y };
    const on = this.s.selectedEnum === ev.name;
    const referencedBySelected = !on && ev.referenced_by.some((tb) => sel.has(tb));
    const eDim = focusSub && !ev.referenced_by.some((tb) => focusSub.tables.has(tb)) ? `opacity:${FOCUS_DIM};` : '';
    const eDiff = dv?.enums.get(ev.name);
    const valRows = (ev.values.length
      ? ev.values.map((v) => {
          const vs = eDiff?.values.get(v);
          return `<div class="ev${vs ? ` ${diffStatusClass(vs)}` : ''}" role="listitem"><span class="ev-ic">${vs ? diffMark(vs) : ICON('Dot', 12)}</span>${esc(v)}</div>`;
        }).join('')
      : `<div class="ev" role="listitem" style="color:var(--faint)">${translate("(vazio)")}</div>`) + (eDiff ? renderEnumGhostValues(eDiff) : '');
    const enumLabel = translate(ev.values.length === 1 ? 'Enum {}, 1 valor' : 'Enum {}, {} valores', ev.name, ev.values.length) + (on ? `, ${translate('selecionada')}` : '');
    return `<div class="card enum-card ${on ? 'sel' : ''}${eDiff ? ` ${diffStatusClass(eDiff.status)}` : ''}" role="group" tabindex="0" aria-label="${esc(enumLabel)}" data-enum="${esc(ev.name)}" style="${eDim}left:${p.x}px;top:${p.y}px;${referencedBySelected ? 'border-color:var(--accent);' : ''}">
        <div class="head"><span style="color:var(--accent);display:flex">${ICON('List', 14)}</span>
        <div class="nm">${esc(ev.name)}</div><span class="tag">ENUM</span></div>
        <div class="rows" role="list">${valRows}</div></div>`;
  }

  /** Tabelas e enums removidos (modo Comparar), nas posições fantasmas. */
  private removedGhostsHtml(dv: DiffView, ghostPos: Record<string, Pt>): string {
    let html = '';
    for (const tbl of dv.removedTables) {
      const p = ghostPos[qualifiedTableName(tbl)];
      if (p) html += renderGhostTable(tbl, p);
    }
    for (const en of dv.removedEnums) {
      const p = ghostPos[`enum:${en.name}`];
      if (p) html += renderGhostEnum(en, p);
    }
    return html;
  }

  /** Troca o DOM do mundo preservando o foco do cartão e reanexando os fantasmas que somem. */
  private commitWorld(w: HTMLElement, html: string): void {
    const focused = document.activeElement instanceof HTMLElement && w.contains(document.activeElement)
      ? document.activeElement.closest<HTMLElement>('.card, .gblock')
      : null;
    const focusKey = focused?.dataset.table !== undefined
      ? `.card[data-table="${cssQ(focused.dataset.table)}"]`
      : focused?.dataset.enum !== undefined ? `.card[data-enum="${cssQ(focused.dataset.enum)}"]`
      : focused?.dataset.block !== undefined ? `.gblock[data-block="${cssQ(focused.dataset.block)}"]` : null;
    w.innerHTML = html;
    if (focusKey) w.querySelector<HTMLElement>(focusKey)?.focus({ preventScroll: true });
    this.ctx.render.announceSelection();
    // cartões excluídos somem aos poucos (clones fora do fluxo de eventos)
    const now = performance.now();
    this.s.ghosts = this.s.ghosts.filter((gh) => now - gh.t0 < MOTION.base);
    for (const gh of this.s.ghosts) {
      gh.node.style.setProperty('--fx-dur', `${MOTION.base}ms`);
      gh.node.style.setProperty('--fx-delay', `-${Math.round(now - gh.t0)}ms`);
      w.appendChild(gh.node);
    }
    this.ctx.render.applyFx();
    this.drawMarquee();
  }

  /** Só o retângulo: no arrasto do marquee não refaz o mundo (custava ~70ms/evento com 150 tabelas). */
  drawMarquee(): void {
    const m = this.s.els['marquee'];
    if (this.s.drag?.kind === 'marquee') {
      const d = this.s.drag;
      const a = this.ctx.canvas.worldToScreen(d.start), b = this.ctx.canvas.worldToScreen(d.now);
      m.style.display = 'block';
      m.style.left = Math.min(a.x, b.x) + 'px';
      m.style.top = Math.min(a.y, b.y) + 'px';
      m.style.width = Math.abs(a.x - b.x) + 'px';
      m.style.height = Math.abs(a.y - b.y) + 'px';
    } else {
      m.style.display = 'none';
    }
  }

  /** Minimapa visível: escolha do usuário ou, sem ela, só em diagramas grandes (#251). */
  minimapShown(): boolean {
    const tables = this.s.schema.tables.length;
    return tables > 0 && effectiveMinimap(this.s.prefs.minimapOpen, tables);
  }

  renderMinimap(): void {
    const el = this.s.els['minimap'];
    if (!el) return;
    const visible = this.minimapShown() && !!this.s.scene;
    el.style.display = visible ? 'block' : 'none';
    const leg = this.s.els['legend'];
    if (leg) leg.style.bottom = visible ? '202px' : '56px';
    if (!visible || !this.s.scene) {
      this.s.minimapXform = null;
      this.s.minimapVpRect = null;
      return;
    }
    const g = getGlass(this.s.prefs.mode, 1, this.s.prefs.translucent);
    const dark = this.s.prefs.mode === 'dark';
    const r = this.s.els['surface'].getBoundingClientRect();
    const vw = Math.max(1, r.width || this.s.viewport?.x || 800);
    const vh = Math.max(1, r.height || this.s.viewport?.y || 600);
    const vpX = -this.s.pan.x / this.s.zoom;
    const vpY = -this.s.pan.y / this.s.zoom;
    const vpW = vw / this.s.zoom;
    const vpH = vh / this.s.zoom;
    let minX = vpX, minY = vpY, maxX = vpX + vpW, maxY = vpY + vpH;
    for (const tv of this.s.scene.tables) {
      const p = this.s.positions[tv.name];
      if (!p || tv.collapsed_in) continue;
      minX = Math.min(minX, p.x);
      minY = Math.min(minY, p.y);
      maxX = Math.max(maxX, p.x + CARD_W);
      maxY = Math.max(maxY, p.y + tv.h);
    }
    for (const b of this.s.scene.blocks ?? []) {
      minX = Math.min(minX, b.x);
      minY = Math.min(minY, b.y);
      maxX = Math.max(maxX, b.x + b.w);
      maxY = Math.max(maxY, b.y + b.h);
    }
    for (const ev of this.s.scene.enums || []) {
      const p = this.s.positions[`enum:${ev.name}`] || ev;
      minX = Math.min(minX, p.x);
      minY = Math.min(minY, p.y);
      maxX = Math.max(maxX, p.x + ev.w);
      maxY = Math.max(maxY, p.y + ev.h);
    }
    const ghosts = this.ctx.diffs.diffGhostRects();
    ({ minX, minY, maxX, maxY } = extendBounds({ minX, minY, maxX, maxY }, ghosts));
    const margin = 40;
    const xf = computeMinimapTransform(minX - margin, minY - margin, maxX + margin, maxY + margin, MINIMAP_W, MINIMAP_H, MINIMAP_PAD);
    this.s.minimapXform = xf;
    const sel = new Set(this.s.selection);
    let svg = '';
    for (const gr of canvasGroups(this.s.scene.groups, this.s.schema, this.s.positions, this.s.scene.tables)) {
      const a = worldToMap(xf, gr.x, gr.y);
      const b = worldToMap(xf, gr.x + gr.w, gr.y + gr.h);
      svg += `<rect x="${a.x.toFixed(1)}" y="${a.y.toFixed(1)}" width="${Math.max(2, b.x - a.x).toFixed(1)}" height="${Math.max(2, b.y - a.y).toFixed(1)}" rx="3" fill="${hexWithAlpha(gr.color, dark ? 0.14 : 0.16)}" stroke="${hexWithAlpha(gr.color, 0.35)}" stroke-width="1"/>`;
    }
    for (const ev of this.s.scene.enums || []) {
      const p = this.s.positions[`enum:${ev.name}`] || ev;
      const a = worldToMap(xf, p.x, p.y);
      const b = worldToMap(xf, p.x + ev.w, p.y + ev.h);
      svg += `<rect x="${a.x.toFixed(1)}" y="${a.y.toFixed(1)}" width="${Math.max(3, b.x - a.x).toFixed(1)}" height="${Math.max(3, b.y - a.y).toFixed(1)}" rx="2" fill="${g.textFaint}" fill-opacity="0.45"/>`;
    }
    for (const r of ghosts) {
      const a = worldToMap(xf, r.x, r.y);
      const b = worldToMap(xf, r.x + r.w, r.y + r.h);
      svg += `<rect class="minimap-ghost" x="${a.x.toFixed(1)}" y="${a.y.toFixed(1)}" width="${Math.max(3, b.x - a.x).toFixed(1)}" height="${Math.max(3, b.y - a.y).toFixed(1)}" rx="2" fill="none" stroke="${DIFF_STATUS_COLOR_VAR.removed}" stroke-width="1" stroke-dasharray="${MINIMAP_GHOST_DASH}"/>`;
    }
    for (const b of this.s.scene.blocks ?? []) {
      const a = worldToMap(xf, b.x, b.y);
      const z = worldToMap(xf, b.x + b.w, b.y + b.h);
      const on = this.s.selectedBlocks.includes(b.group);
      const alpha = dark ? GROUP_COLLAPSE_UI.MINIMAP_FILL_ALPHA_DARK : GROUP_COLLAPSE_UI.MINIMAP_FILL_ALPHA_LIGHT;
      svg += `<rect class="mm-block" x="${a.x.toFixed(1)}" y="${a.y.toFixed(1)}" width="${Math.max(3, z.x - a.x).toFixed(1)}" height="${Math.max(3, z.y - a.y).toFixed(1)}" rx="3" fill="${on ? g.accent : hexWithAlpha(b.color, alpha)}" stroke="${hexWithAlpha(b.color, GROUP_BLOCK_STYLE.BORDER_ALPHA)}" stroke-width="1"/>`;
    }
    for (const tv of this.s.scene.tables) {
      const p = this.s.positions[tv.name];
      if (!p || tv.collapsed_in) continue;
      const a = worldToMap(xf, p.x, p.y);
      const b = worldToMap(xf, p.x + CARD_W, p.y + tv.h);
      const isSel = sel.has(tv.name);
      const fill = isSel ? g.accent : (tv.tint || g.textMuted);
      svg += `<rect x="${a.x.toFixed(1)}" y="${a.y.toFixed(1)}" width="${Math.max(3, b.x - a.x).toFixed(1)}" height="${Math.max(3, b.y - a.y).toFixed(1)}" rx="2" fill="${fill}" fill-opacity="${isSel ? 1 : 0.75}"/>`;
    }
    const va = worldToMap(xf, vpX, vpY);
    const vb = worldToMap(xf, vpX + vpW, vpY + vpH);
    const vr = { x: va.x, y: va.y, w: Math.max(8, vb.x - va.x), h: Math.max(6, vb.y - va.y) };
    this.s.minimapVpRect = vr;
    svg += `<rect x="${vr.x.toFixed(1)}" y="${vr.y.toFixed(1)}" width="${vr.w.toFixed(1)}" height="${vr.h.toFixed(1)}" rx="3" fill="${hexWithAlpha(g.accent, 0.14)}" stroke="${g.accent}" stroke-width="1.5"/>`;
    el.innerHTML = `<svg viewBox="0 0 ${MINIMAP_W} ${MINIMAP_H}" aria-hidden="true">${svg}</svg>`;
  }

  renderLegend(): void {
    const el = this.s.els['legend'];
    this.ctx.render.setShown(el, this.s.prefs.legend, 'block', null);
    if (!this.s.prefs.legend) return;
    const row = (vis: string, label: string) => `<div class="lr"><span class="lv">${vis}</span>${t(label)}</div>`;
    el.innerHTML = `<div class="lh">${t("LEGENDA")}<span class="grow"></span><button class="ib sm" data-act="ToggleLegend" title="${t("Fechar")}">${ICON('X', 13)}</button></div>
      ${row(`<span style="color:var(--accent);display:flex">${ICON('KeyRound', 12)}</span>`, 'Chave primária')}
      ${row(`<span style="color:var(--link);display:flex">${ICON('Link', 12)}</span>`, 'Chave estrangeira')}
      ${row('<span class="mono" style="font:600 9.5px var(--mono);color:var(--faint)">NN</span>', 'Obrigatório (NN) · Único (UQ)')}
      ${row('<span class="ln-s" style="height:1.5px;background:var(--rel-line)"></span>', 'Relação (coluna → coluna)')}
      ${row('<span class="mono" style="font:600 9.5px var(--mono);color:var(--muted)">N·1</span>', 'Cardinalidade: muitos · um')}
      ${row('<span class="ln-s" style="height:2.5px;background:var(--accent)"></span>', 'Tabela selecionada e relações')}`;
  }
}
