/**
 * Viewport (pan/zoom/fit), foco em tabelas e a máquina de estados de arrasto do canvas (ponteiro, roda, teclado nos cartões).
 */

import { edgeKey, qualifiedEndpointTable, qualifiedTableName } from '../types';
import { CARD_W, MIN_ZOOM, MAX_ZOOM } from '../glass';
import { CANVAS_EDIT, COLLAB_UI, FREE_SPOT, GROUP_COLLAPSE_UI, LINK_DRAG_UI, TOOLS_DOCK, TOOLS_ISLAND } from '../constants';
import { screenBoxToWorld, type Box } from '../view-defaults';
import { panCamera, pinchCamera } from '../touch-gesture';
import { cardHeightOf } from '../card-detail';
import { MINIMAP_H, MINIMAP_W, panForMapPoint } from '../minimap';
import { t as translate } from '../i18n';
import { curvedEdge } from '../edge-path';
import { MOTION } from '../motion';
import { canvasGroups } from '../scene-style';
import { extendBounds } from '../diff/layout';
import { Dirty } from './shared';
import type { LinkDrop, Pt } from './state';
import { WorkbenchPart } from './part';

export class CanvasController extends WorkbenchPart {
  /** Geometria da tabela na cena (altura visível e colunas escondidas pelo nível de detalhe). */
  visualOf(name: string) {
    return this.s.scene?.tables.find((tv) => tv.name === name);
  }

  viewCenter(): Pt {
    const r = this.s.els['surface'].getBoundingClientRect();
    return { x: (r.width / 2 - this.s.pan.x) / this.s.zoom, y: (r.height / 2 - this.s.pan.y) / this.s.zoom };
  }

  /** Parte visível do canvas em unidades do mundo; `null` sem layout. */
  visibleWorldRect(): Box | null {
    const r = this.s.els['surface'].getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return null;
    return screenBoxToWorld({ x: 0, y: 0, w: r.width, h: r.height }, this.s.pan, this.s.zoom);
  }

  /** Legenda e Minimapa abertos, em unidades do mundo (a tabela nova não nasce embaixo deles). */
  overlayWorldRects(): Box[] {
    const sr = this.s.els['surface'].getBoundingClientRect();
    const out: Box[] = [];
    for (const id of FREE_SPOT.OVERLAY_IDS) {
      const el = this.s.els[id];
      if (!el || el.style.display === 'none') continue;
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) continue;
      out.push(screenBoxToWorld({ x: r.left - sr.left, y: r.top - sr.top, w: r.width, h: r.height }, this.s.pan, this.s.zoom));
    }
    return out;
  }

  // ───────────────────────── câmera ─────────────────────────

  fit(): void {
    this.ctx.collab.stopFollowing();
    const r = this.s.els['surface'].getBoundingClientRect();
    if (!this.s.scene || r.width === 0) return;
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    // só nós visíveis: tabelas escondidas contam pelo bloco
    for (const t of this.s.scene.tables) {
      if (t.collapsed_in) continue;
      const p = this.s.positions[t.name] || t;
      x0 = Math.min(x0, p.x); y0 = Math.min(y0, p.y);
      x1 = Math.max(x1, p.x + CARD_W); y1 = Math.max(y1, p.y + t.h);
    }
    for (const g of [...this.s.scene.groups, ...(this.s.scene.blocks ?? [])]) {
      x0 = Math.min(x0, g.x); y0 = Math.min(y0, g.y);
      x1 = Math.max(x1, g.x + g.w); y1 = Math.max(y1, g.y + g.h);
    }
    for (const e of this.s.scene.enums ?? []) {
      const p = this.s.positions[`enum:${e.name}`] || e;
      x0 = Math.min(x0, p.x); y0 = Math.min(y0, p.y);
      x1 = Math.max(x1, p.x + e.w); y1 = Math.max(y1, p.y + e.h);
    }
    if (!Number.isFinite(x0)) return;
    ({ minX: x0, minY: y0, maxX: x1, maxY: y1 } = extendBounds({ minX: x0, minY: y0, maxX: x1, maxY: y1 }, this.ctx.diffs.diffGhostRects()));
    const w = x1 - x0, h = y1 - y0;
    // a ilha de ferramentas flutua na borda escolhida (cresce com a escala da UI): o diagrama fica fora dela
    const tr = this.s.els['tools']?.getBoundingClientRect();
    const dock = this.s.prefs.toolsDock;
    const gap = TOOLS_ISLAND.FIT_GAP_PX;
    const hasTools = !!tr && tr.width > 0;
    const left = dock === TOOLS_DOCK.LEFT ? (hasTools ? Math.max(0, tr.right - r.left) + gap : 60) : gap;
    const right = dock === TOOLS_DOCK.RIGHT && hasTools ? Math.max(0, r.right - tr.left) + gap : gap;
    const top = dock === TOOLS_DOCK.TOP && hasTools ? Math.max(0, tr.bottom - r.top) + gap / 2 : 0;
    const bottom = dock === TOOLS_DOCK.BOTTOM && hasTools ? Math.max(0, r.bottom - tr.top) + gap / 2 : 0;
    const avail = Math.max(1, r.width - left - right);
    const availH = Math.max(1, r.height - 140 - top - bottom);
    const z = Math.min(Math.max(Math.min(avail / w, availH / h, 1.2), MIN_ZOOM), MAX_ZOOM);
    this.s.zoom = z;
    this.s.pan = { x: left + (avail - w * z) / 2 - x0 * z, y: top + (r.height - top - bottom - h * z) / 2 - y0 * z + 14 };
    this.s.needsFit = false;
    this.ctx.sessions.scheduleSessionSave();
  }

  /** Pan (um dedo) ou pinça (dois) entre duas leituras dos toques, em px da janela (#252). */
  touchCamera(before: Pt[], after: Pt[]): void {
    if (before.length === 0 || before.length !== after.length) return;
    this.ctx.collab.stopFollowing();
    // a pinça gira em torno do meio dos dedos, em px relativos à superfície (como o pan)
    const r = this.s.els['surface'].getBoundingClientRect();
    const local = (p: Pt): Pt => ({ x: p.x - r.left, y: p.y - r.top });
    const cam = { zoom: this.s.zoom, pan: this.s.pan };
    const next = before.length === 1
      ? panCamera(cam, before[0], after[0])
      : pinchCamera(cam, [local(before[0]), local(before[1])], [local(after[0]), local(after[1])], { min: MIN_ZOOM, max: MAX_ZOOM });
    const zoomed = next.zoom !== this.s.zoom;
    this.s.zoom = next.zoom;
    this.s.pan = next.pan;
    this.ctx.sessions.scheduleSessionSave();
    if (zoomed) this.ctx.render.scheduleRender();
    else this.ctx.render.scheduleCamera();
  }

  zoomAt(cx: number, cy: number, factor: number): void {
    this.ctx.collab.stopFollowing();
    const z = Math.min(Math.max(this.s.zoom * factor, MIN_ZOOM), MAX_ZOOM);
    const k = z / this.s.zoom;
    this.s.pan = { x: cx - (cx - this.s.pan.x) * k, y: cy - (cy - this.s.pan.y) * k };
    this.s.zoom = z;
    this.ctx.sessions.scheduleSessionSave();
  }

  private toWorld(e: { clientX: number; clientY: number }): Pt {
    const r = this.s.els['surface'].getBoundingClientRect();
    return { x: (e.clientX - r.left - this.s.pan.x) / this.s.zoom, y: (e.clientY - r.top - this.s.pan.y) / this.s.zoom };
  }

  worldToScreen(p: Pt): Pt {
    return { x: p.x * this.s.zoom + this.s.pan.x, y: p.y * this.s.zoom + this.s.pan.y };
  }

  focusTable(name: string, highlightCol: string | null = null): void {
    // tabela escondida: expande o grupo antes; se não puder (quem só vê a sala), foca o bloco
    const stillHidden = this.ctx.groups.revealTable(name);
    if (stillHidden) {
      this.focusBlock(stillHidden);
      return;
    }
    const p = this.s.positions[name];
    const t = this.s.schema.tables.find((x) => qualifiedTableName(x) === name);
    if (!p || !t) return;
    const height = cardHeightOf(t, this.visualOf(name));
    this.ctx.collab.stopFollowing();
    this.s.selection = [name];
    this.s.selectedRef = null;
    this.s.selectedEnum = null;
    this.s.highlightedColumn = highlightCol ? [name, highlightCol] : null;
    if (highlightCol) {
      this.s.openColTable = name;
      this.s.openCol = highlightCol;
    }
    this.s.top = name;
    this.s.prefs.inspector = true;
    this.ctx.prefsStore.savePrefs();
    this.ctx.render.renderAll(); // seleção e inspector já; a câmera desliza até a tabela
    const r = this.s.els['surface'].getBoundingClientRect();
    const targetZoom = this.s.zoom < 0.85 ? 1 : this.s.zoom;
    this.ctx.render.glide(() => {
      this.s.zoom = targetZoom;
      this.s.pan = {
        x: r.width / 2 - (p.x + CARD_W / 2) * targetZoom,
        y: r.height / 2 - (p.y + height / 2) * targetZoom,
      };
    });
  }

  /** Seleciona o bloco e centraliza a vista nele (navegação sem poder expandir). */
  focusBlock(group: string): void {
    const b = this.ctx.groups.block(group);
    if (!b) return;
    this.ctx.collab.stopFollowing();
    this.ctx.groups.selectBlock(group, false);
    this.ctx.render.renderAll();
    const r = this.s.els['surface'].getBoundingClientRect();
    const targetZoom = this.s.zoom < 0.85 ? 1 : this.s.zoom;
    this.ctx.render.glide(() => {
      this.s.zoom = targetZoom;
      this.s.pan = { x: r.width / 2 - (b.x + b.w / 2) * targetZoom, y: r.height / 2 - (b.y + b.h / 2) * targetZoom };
    });
  }

  /** Retângulo de mundo do nó que mostra `table`: o bloco, se ela estiver escondida (presença da sala). */
  nodeRectOfTable(table: string): { x: number; y: number; w: number; h: number } | null {
    const group = this.ctx.groups.hiddenGroup(table);
    const b = group ? this.ctx.groups.block(group) : undefined;
    if (b) return { x: b.x, y: b.y, w: b.w, h: b.h };
    const p = this.s.positions[table];
    if (!p) return null;
    const t = this.s.schema.tables.find((x) => qualifiedTableName(x) === table);
    return { x: p.x, y: p.y, w: CARD_W, h: t ? cardHeightOf(t, this.visualOf(table)) : COLLAB_UI.FALLBACK_CARD_H };
  }

  focusEnum(name: string): void {
    const ev = this.s.scene?.enums?.find((e) => e.name === name);
    const p = this.s.positions[`enum:${name}`] || (ev ? { x: ev.x, y: ev.y } : null);
    if (!ev || !p) return;
    this.ctx.collab.stopFollowing();
    this.s.selection = [];
    this.s.selectedRef = null;
    this.s.selectedEnum = name;
    this.s.highlightedColumn = null;
    this.s.prefs.inspector = true;
    this.ctx.prefsStore.savePrefs();
    this.ctx.render.renderAll();
    const r = this.s.els['surface'].getBoundingClientRect();
    const targetZoom = this.s.zoom < 0.85 ? 1 : this.s.zoom;
    this.ctx.render.glide(() => {
      this.s.zoom = targetZoom;
      this.s.pan = {
        x: r.width / 2 - (p.x + ev.w / 2) * targetZoom,
        y: r.height / 2 - (p.y + ev.h / 2) * targetZoom,
      };
    });
  }

  /** Computes 1-hop or 2-hop FK neighborhood subgraph from current selection (mirrors `Schema::neighborhood`). */
  focusSubgraph(): { tables: Set<string>; edges: Set<string> } | null {
    if (!this.s.focusMode || this.s.selection.length === 0 || !this.s.scene) return null;
    const visited = new Set<string>(this.s.selection);
    let frontier = new Set<string>(this.s.selection);
    const edges = new Set<string>();
    for (let step = 0; step < this.s.focusDepth; step++) {
      if (frontier.size === 0) break;
      const next = new Set<string>();
      for (const e of this.s.scene.edges) {
        const tf = frontier.has(e.from_table);
        const tt = frontier.has(e.to_table);
        if (tf || tt) {
          edges.add(edgeKey(e));
          if (!visited.has(e.from_table)) next.add(e.from_table);
          if (!visited.has(e.to_table)) next.add(e.to_table);
        }
      }
      // relações com tabelas escondidas não estão em `edges` (viram ligações de bloco): o esquema conta
      for (const r of this.s.schema.refs) {
        const a = qualifiedEndpointTable(r.from), b = qualifiedEndpointTable(r.to);
        if (frontier.has(a) && !visited.has(b)) next.add(b);
        if (frontier.has(b) && !visited.has(a)) next.add(a);
      }
      for (const n of next) visited.add(n);
      frontier = next;
    }
    return { tables: visited, edges };
  }

  panFromMinimap(clientX: number, clientY: number, grabX: number, grabY: number): void {
    const el = this.s.els['minimap'];
    if (!el || !this.s.minimapXform) return;
    this.ctx.collab.stopFollowing();
    const mr = el.getBoundingClientRect();
    const mx = ((clientX - mr.left) / Math.max(1, mr.width)) * MINIMAP_W - grabX;
    const my = ((clientY - mr.top) / Math.max(1, mr.height)) * MINIMAP_H - grabY;
    const sr = this.s.els['surface'].getBoundingClientRect();
    this.s.pan = panForMapPoint(this.s.minimapXform, mx, my, this.s.zoom, sr.width || 800, sr.height || 600);
    this.ctx.render.applyCamera();
  }

  selectEdge(hit: HTMLElement): void {
    this.s.selection = [];
    this.s.selectedBlocks = [];
    this.s.selectedEnum = null;
    this.s.selectedRef = { from_table: hit.dataset.fromTable!, from_col: hit.dataset.fromCol!, to_table: hit.dataset.toTable!, to_col: hit.dataset.toCol! };
  }

  moveEdge(dx: number, dy: number): void {
    if (!this.s.selectedRef || (!dx && !dy)) return;
    const key = edgeKey(this.s.selectedRef);
    const old = this.s.edges[key];
    let offset: Pt = { x: old?.dx ?? 0, y: old?.dy ?? 0 };
    if (old?.straight) {
      offset = { x: 0, y: 0 };
      const edge = this.s.scene?.edges.find((e) => edgeKey(e) === key);
      const a = edge && this.s.positions[edge.from_table], b = edge && this.s.positions[edge.to_table];
      if (edge && a && b) {
        const straight = curvedEdge(a.x, edge.ay, b.x, edge.by, old).midpoint;
        const auto = curvedEdge(a.x, edge.ay, b.x, edge.by).midpoint;
        offset = { x: (straight.x - auto.x) / 0.75, y: (straight.y - auto.y) / 0.75 };
      }
    }
    this.s.edges[key] = { dx: offset.x + dx / 0.75, dy: offset.y + dy / 0.75 };
  }

  onDown(e: MouseEvent): void {
    const t = e.target as HTMLElement;
    this.ctx.render.stopTween();
    this.ctx.overlays.closeMenus();
    this.s.els['surface'].focus();
    if (t.closest('.island, .legend, .empty')) return;
    if (e.button === 1 || this.s.tool === 'hand' || this.s.space) {
      this.s.drag = { kind: 'pan', lx: e.clientX, ly: e.clientY };
      e.preventDefault();
      this.ctx.render.scheduleRender();
      return;
    }
    if (e.button !== 0) return;
    const wp = this.toWorld(e);
    if (t.closest('[data-edge-handle]') && this.s.selectedRef) {
      this.s.drag = { kind: 'edge', last: wp, snapshot: this.ctx.history.captureSnapshot(), moved: false };
      e.preventDefault();
      return;
    }
    const edgeHit = t.closest('[data-edge]') as HTMLElement | null;
    if (edgeHit) {
      this.selectEdge(edgeHit);
      this.ctx.render.scheduleRender();
      return;
    }
    const port = t.closest('[data-port]') as HTMLElement | null;
    if (port) {
      this.s.selectedRef = null;
      this.s.drag = { kind: 'link', table: port.dataset.table!, col: port.dataset.col!, now: wp };
      e.preventDefault();
      this.ctx.render.scheduleRender();
      return;
    }
    const plus = t.closest('[data-addcol]') as HTMLElement | null;
    if (plus) {
      this.s.selectedRef = null;
      this.s.selection = [plus.dataset.addcol!];
      this.ctx.doc.dispatch({ action: 'add_column', payload: { table: plus.dataset.addcol! } });
      return;
    }
    // botões de recolher/expandir: o clique (delegado) age; nada de arrasto ou seleção
    if (t.closest(`[data-act="${GROUP_COLLAPSE_UI.ACT_TOGGLE}"]`)) return;
    const blk = t.closest<HTMLElement>('[data-block]');
    if (blk) {
      this.onBlockDown(blk.dataset.block!, e, wp);
      return;
    }
    const gl = t.closest('[data-group]') as HTMLElement | null;
    if (gl) {
      this.s.selectedRef = null;
      this.s.dragStartPositions = this.ctx.history.clonePositions();
      this.s.drag = { kind: 'group', name: gl.dataset.group!, last: wp };
      this.ctx.render.scheduleRender();
      return;
    }
    const card = t.closest('.card') as HTMLElement | null;
    if (card && card.dataset.enum) {
      this.s.selectedRef = null;
      this.s.selection = [];
      const enumName = card.dataset.enum;
      this.s.selectedEnum = enumName;
      if (e.detail >= 2) {
        this.ctx.actions.runAction('RenameSelected');
        return;
      }
      this.s.dragStartPositions = this.ctx.history.clonePositions();
      this.s.drag = { kind: 'enum', name: enumName, last: wp };
      this.ctx.render.scheduleRender();
      return;
    }
    if (card) {
      this.s.selectedRef = null;
      this.s.selectedEnum = null;
      const name = card.dataset.table!;
      if (!e.shiftKey && !this.s.selection.includes(name)) this.s.selectedBlocks = [];
      if (e.shiftKey) {
        this.s.selection = this.s.selection.includes(name) ? this.s.selection.filter((n) => n !== name) : [...this.s.selection, name];
      } else if (!this.s.selection.includes(name)) {
        this.s.selection = [name];
      }
      this.s.top = name;
      if (e.detail >= 2) {
        this.s.selection = [name];
        this.ctx.actions.runAction('RenameSelected');
        return;
      }
      if (this.ctx.collab.isViewer()) {
        this.ctx.render.scheduleRender();
        return;
      }
      this.s.dragStartPositions = this.ctx.history.clonePositions();
      this.s.snapGuides = [];
      const base: Record<string, Pt> = {};
      for (const n of this.s.selection) {
        const p = this.s.positions[n];
        if (p) base[n] = { x: p.x, y: p.y };
      }
      this.s.drag = { kind: 'cards', start: wp, last: wp, base };
      this.ctx.render.fxStart('.card.sel', 'fx-lift', MOTION.fast);
      this.ctx.render.scheduleRender();
      return;
    }
    this.s.selectedRef = null;
    this.s.selectedEnum = null;
    if (!e.shiftKey) {
      this.s.focusMode = false;
      this.s.highlightedColumn = null;
    }
    const base = e.shiftKey ? [...this.s.selection] : [];
    this.s.selection = base;
    if (!e.shiftKey) this.s.selectedBlocks = [];
    this.s.drag = { kind: 'marquee', start: wp, now: wp, base };
    this.ctx.render.scheduleRender();
  }

  /** Bloco: seleciona (Shift soma), duplo clique expande e arrastar move as tabelas escondidas (D4). */
  private onBlockDown(group: string, e: MouseEvent, wp: Pt): void {
    if (e.detail >= 2) {
      this.ctx.groups.toggleGroup(group);
      return;
    }
    this.ctx.groups.selectBlock(group, e.shiftKey);
    if (this.ctx.collab.isViewer()) {
      this.ctx.render.scheduleRender();
      return;
    }
    this.s.dragStartPositions = this.ctx.history.clonePositions();
    this.s.drag = { kind: 'block', name: group, last: wp };
    this.ctx.render.scheduleRender();
  }

  onMove(e: MouseEvent): void {
    const wp = this.toWorld(e);
    this.ctx.collab.notifyLocalAwareness(wp.x, wp.y);
    const d = this.s.drag;
    if (!d) return;
    if (d.kind === 'pan') {
      this.ctx.collab.stopFollowing();
      this.s.pan = { x: this.s.pan.x + e.clientX - d.lx, y: this.s.pan.y + e.clientY - d.ly };
      d.lx = e.clientX; d.ly = e.clientY;
      this.ctx.render.scheduleCamera();
      return;
    } else if (d.kind === 'edge') {
      const dx = wp.x - d.last.x, dy = wp.y - d.last.y;
      d.last = wp;
      if (dx || dy) { this.moveEdge(dx, dy); d.moved = true; }
    } else if (d.kind === 'cards') {
      d.last = wp;
      this.applyCardDragSnap(d.start, wp, d.base, e.altKey);
      this.queueEdges();
    } else if (d.kind === 'enum') {
      const dx = wp.x - d.last.x, dy = wp.y - d.last.y;
      d.last = wp;
      const key = `enum:${d.name}`;
      const p = this.s.positions[key];
      if (p) { p.x += dx; p.y += dy; }
    } else if (d.kind === 'group') {
      const dx = wp.x - d.last.x, dy = wp.y - d.last.y;
      d.last = wp;
      const g = this.s.schema.groups.find((x) => x.name === d.name);
      for (const n of g?.tables || []) {
        const p = this.s.positions[n];
        if (p) { p.x += dx; p.y += dy; }
      }
      this.queueEdges();
    } else if (d.kind === 'block') {
      const dx = wp.x - d.last.x, dy = wp.y - d.last.y;
      d.last = wp;
      this.ctx.groups.translateGroup(d.name, dx, dy);
      this.queueEdges();
    } else if (d.kind === 'marquee') {
      d.now = wp;
      this.ctx.world.drawMarquee();
      return;
    } else if (d.kind === 'link') {
      d.now = wp;
      d.target = this.linkDropAt(e.clientX, e.clientY, d.table);
    }
    this.ctx.render.scheduleRender();
  }

  private applyCardDragSnap(start: Pt, now: Pt, base: Record<string, Pt>, altBypass: boolean): void {
    const rawDx = now.x - start.x;
    const rawDy = now.y - start.y;
    const dragged = new Set(this.s.selection);
    let minX = Number.POSITIVE_INFINITY;
    let minY = Number.POSITIVE_INFINITY;
    let maxX = Number.NEGATIVE_INFINITY;
    let maxY = Number.NEGATIVE_INFINITY;
    const others: { x: number; y: number; w: number; h: number }[] = [];

    for (const t of this.s.schema.tables) {
      const name = qualifiedTableName(t);
      const h = cardHeightOf(t, this.visualOf(name));
      if (dragged.has(name)) {
        const bp = base[name];
        if (!bp) continue;
        const rx = bp.x + rawDx;
        const ry = bp.y + rawDy;
        minX = Math.min(minX, rx);
        minY = Math.min(minY, ry);
        maxX = Math.max(maxX, rx + CARD_W);
        maxY = Math.max(maxY, ry + h);
      } else if (!this.ctx.groups.hiddenGroup(name)) {
        const op = this.s.positions[name];
        if (op) others.push({ x: op.x, y: op.y, w: CARD_W, h });
      }
    }
    // guias de alinhamento seguem só o que está visível: os blocos no lugar das tabelas escondidas
    for (const b of this.s.scene?.blocks ?? []) others.push({ x: b.x, y: b.y, w: b.w, h: b.h });

    let snapDx = 0;
    let snapDy = 0;
    this.s.snapGuides = [];

    if (Number.isFinite(minX) && !altBypass && this.s.wasm?.snap_drag_rect && !this.s.engineFailed) {
      const moving = { x: minX, y: minY, w: maxX - minX, h: maxY - minY };
      try {
        const res = this.s.wasm.snap_drag_rect(moving, others, {
          smart_guides: true,
          grid_snap: this.s.gridSnap,
        });
        snapDx = res.x - moving.x;
        snapDy = res.y - moving.y;
        this.s.snapGuides = res.guides;
      } catch {
        this.s.snapGuides = [];
      }
    }

    for (const n of this.s.selection) {
      const bp = base[n];
      const p = this.s.positions[n];
      if (bp && p) {
        p.x = bp.x + rawDx + snapDx;
        p.y = bp.y + rawDy + snapDy;
        this.ctx.collab.notifyLocalTablePos(n, p.x, p.y);
      }
    }
  }

  /** Recalcula rotas ortogonais com as posições atuais (Wasm: `layout::route`). */
  recomputeEdges(): void {
    this.s.edgesDirty = false;
    if (this.s.engineFailed || this.s.destroyed || !this.s.wasm) return;
    try {
      const session = this.ctx.doc.analysisSession();
      if (session && this.s.scene) {
        // sem reparse: só as arestas; as molduras de grupo seguem as posições em TS
        const edges = session.route_edges(this.s.positions);
        const groups = canvasGroups(this.s.scene.groups, this.s.schema, this.s.positions, this.s.scene.tables);
        const lineage_edges = session.route_lineage_edges?.(this.s.positions) ?? this.s.scene.lineage_edges;
        const grouped_links = this.s.scene.blocks?.length
          ? session.route_grouped_links?.(this.s.positions) ?? this.s.scene.grouped_links
          : this.s.scene.grouped_links;
        this.s.scene = { ...this.s.scene, edges, lineage_edges, groups, grouped_links };
      } else {
        this.s.scene = this.s.wasm.compute_scene(this.s.source, this.s.positions);
      }
    } catch (e) { this.ctx.doc.wasmFailed('rotear arestas (arrasto)', e); /* mantém a cena anterior */ }
  }

  /** Pede o reroteamento das arestas para o próximo quadro (vários mousemove por quadro viram um). */
  private queueEdges(): void {
    this.s.edgesDirty = true;
    this.ctx.render.scheduleRender();
  }

  onUp(): void {
    const d = this.s.drag;
    if (!d) return;
    if (this.s.edgesDirty) this.recomputeEdges();
    this.s.drag = null;
    this.s.snapGuides = [];
    if (d.kind === 'cards') this.ctx.render.fxStart('.card.sel', 'fx-drop', MOTION.fast);
    if (d.kind === 'pan') {
      this.ctx.sessions.scheduleSessionSave();
      return;
    }
    if (d.kind === 'edge') {
      if (d.moved) { this.ctx.history.pushHistory(d.snapshot); this.ctx.doc.queueSaveLayout(); }
    } else if (d.kind === 'marquee') {
      const x0 = Math.min(d.start.x, d.now.x), x1 = Math.max(d.start.x, d.now.x);
      const y0 = Math.min(d.start.y, d.now.y), y1 = Math.max(d.start.y, d.now.y);
      if (x1 - x0 > 2 || y1 - y0 > 2) {
        const sel = [...d.base];
        for (const t of this.s.schema.tables) {
          const qname = qualifiedTableName(t);
          if (this.ctx.groups.hiddenGroup(qname)) continue;
          const p = this.s.positions[qname];
          if (p && p.x < x1 && p.x + CARD_W > x0 && p.y < y1 && p.y + cardHeightOf(t, this.visualOf(qname)) > y0 && !sel.includes(qname)) sel.push(qname);
        }
        this.s.selection = sel;
        for (const b of this.s.scene?.blocks ?? []) {
          if (b.x < x1 && b.x + b.w > x0 && b.y < y1 && b.y + b.h > y0 && !this.s.selectedBlocks.includes(b.group)) {
            this.s.selectedBlocks = [...this.s.selectedBlocks, b.group];
          }
        }
      }
    } else if (d.kind === 'link') {
      const el = document.elementFromPoint(this.s.lastMouse.x, this.s.lastMouse.y) as HTMLElement | null;
      // bloco não recebe relação: orienta a expandir o grupo
      const targetBlock = el?.closest<HTMLElement>('[data-block]')?.dataset.block;
      if (targetBlock) {
        this.ctx.chrome.toast(translate(GROUP_COLLAPSE_UI.LINK_REFUSED, targetBlock));
        this.ctx.render.scheduleRender();
        return;
      }
      const drop = this.linkDropAt(this.s.lastMouse.x, this.s.lastMouse.y, d.table);
      if (drop) {
        // sem coluna o núcleo usa a PK única; sem ela recusa e o aviso orienta a soltar numa coluna
        const needsColumn = () => this.ctx.chrome.toast(translate(LINK_DRAG_UI.NEEDS_COLUMN, drop.table));
        this.ctx.doc.dispatch(
          { action: 'add_ref', payload: { from_table: d.table, from_col: d.col, to_table: drop.table, to_col: drop.col ?? '' } },
          drop.col ? undefined : { onError: needsColumn },
        );
      }
    } else {
      if (d.kind === 'block') {
        for (const name of this.ctx.groups.block(d.name)?.tables ?? []) {
          const p = this.s.positions[name];
          if (p) this.ctx.collab.notifyLocalTablePos(name, p.x, p.y);
        }
      }
      if (this.s.dragStartPositions && !this.ctx.history.positionsEqual(this.s.dragStartPositions, this.s.positions)) {
        this.ctx.history.pushHistory({ ...this.ctx.history.captureSnapshot(), positions: this.s.dragStartPositions });
      }
      this.s.dragStartPositions = null;
      this.ctx.doc.queueSaveLayout();
    }
    this.ctx.render.scheduleRender();
  }

  /** Tabela (e coluna) de outra tabela sob o ponto de tela; a própria tabela não é alvo. */
  private linkDropAt(x: number, y: number, from: string): LinkDrop | null {
    const el = document.elementFromPoint(x, y) as HTMLElement | null;
    const table = el?.closest<HTMLElement>(LINK_DRAG_UI.CARD_SELECTOR)?.dataset.table;
    if (!table || table === from) return null;
    const col = el?.closest<HTMLElement>(LINK_DRAG_UI.ROW_SELECTOR)?.dataset.col;
    return col ? { table, col } : { table };
  }

  onWheel(e: WheelEvent): void {
    e.preventDefault();
    this.ctx.render.stopTween();
    const r = this.s.els['surface'].getBoundingClientRect();
    if (e.ctrlKey || e.metaKey) {
      // pinça do touchpad chega como Ctrl+roda com delta pequeno: precisa de ganho maior que a roda do mouse
      const gain = Math.abs(e.deltaY) < 50 && e.deltaMode === 0 ? 0.01 : 0.0025;
      this.zoomAt(e.clientX - r.left, e.clientY - r.top, Math.min(Math.max(1 - e.deltaY * gain, 0.5), 2));
    } else {
      this.ctx.collab.stopFollowing();
      if (e.shiftKey && e.deltaX === 0) {
        this.s.pan.x -= e.deltaY;
      } else {
        this.s.pan.x -= e.deltaX;
        this.s.pan.y -= e.deltaY;
      }
      this.ctx.doc.queueSaveLayout();
      this.ctx.render.scheduleCamera();
      return;
    }
    this.ctx.doc.queueSaveLayout();
    this.ctx.render.invalidate(Dirty.World | Dirty.Islands | Dirty.Status);
  }

  /** Teclado no bloco focado: Enter expande; setas movem as tabelas escondidas (Shift = 1px, senão 8px). */
  blockKey(el: HTMLElement, e: KeyboardEvent): boolean {
    const group = el.dataset.block;
    if (!group) return false;
    if (e.key === GROUP_COLLAPSE_UI.KEY_EXPAND) {
      this.ctx.groups.toggleGroup(group);
      this.s.els['surface'].focus();
      return true;
    }
    const arrows: Record<string, Pt> = {
      ArrowLeft: { x: -1, y: 0 }, ArrowRight: { x: 1, y: 0 }, ArrowUp: { x: 0, y: -1 }, ArrowDown: { x: 0, y: 1 },
    };
    const dir = arrows[e.key];
    if (!dir) return false;
    if (!this.s.selectedBlocks.includes(group)) this.ctx.groups.selectBlock(group, false);
    const step = e.shiftKey ? CANVAS_EDIT.MOVE_STEP_FINE : CANVAS_EDIT.MOVE_STEP;
    this.moveCards([...this.s.selection], dir.x * step, dir.y * step, [...this.s.selectedBlocks]);
    return true;
  }

  /** Teclado no cartão focado: Enter seleciona; setas movem (Shift = 1px, senão 8px). */
  cardKey(card: HTMLElement, e: KeyboardEvent): boolean {
    const table = card.dataset.table;
    const enumName = card.dataset.enum;
    if (e.key === 'Enter' && table !== undefined) {
      this.s.selection = [table];
      this.s.selectedEnum = null;
      this.s.selectedRef = null;
      this.s.top = table;
      this.ctx.render.scheduleRender();
      return true;
    }
    const arrows: Record<string, Pt> = {
      ArrowLeft: { x: -1, y: 0 }, ArrowRight: { x: 1, y: 0 }, ArrowUp: { x: 0, y: -1 }, ArrowDown: { x: 0, y: 1 },
    };
    const dir = arrows[e.key];
    if (!dir || (table === undefined && enumName === undefined)) return false;
    const step = e.shiftKey ? CANVAS_EDIT.MOVE_STEP_FINE : CANVAS_EDIT.MOVE_STEP;
    const keys = table !== undefined
      ? (this.s.selection.includes(table) ? this.s.selection : [table])
      : [`enum:${enumName}`];
    if (table !== undefined && !this.s.selection.includes(table)) {
      this.s.selection = [table];
      this.s.selectedEnum = null;
      this.s.selectedRef = null;
    }
    this.moveCards(keys, dir.x * step, dir.y * step);
    return true;
  }

  /**
   * Move cartões pelo teclado: um passo de desfazer, posição salva e reenviada à sala. Quem só vê
   * (Viewer da sala) não move: avisa e nada muda.
   */
  moveCards(keys: string[], dx: number, dy: number, blocks: string[] = []): void {
    if (this.ctx.collab.blockViewerEdit()) return;
    const moving = keys.filter((k) => this.s.positions[k]);
    const movingBlocks = blocks.filter((g) => this.ctx.groups.block(g));
    if (!moving.length && !movingBlocks.length) return;
    this.ctx.history.pushHistory();
    for (const group of movingBlocks) {
      for (const name of this.ctx.groups.translateGroup(group, dx, dy)) {
        const p = this.s.positions[name];
        if (p) this.ctx.collab.notifyLocalTablePos(name, p.x, p.y);
      }
    }
    if (!moving.length) {
      this.recomputeEdges();
      this.ctx.doc.queueSaveLayout();
      this.ctx.render.scheduleRender();
      const b = this.ctx.groups.block(movingBlocks[0])!;
      this.ctx.render.announce(translate('{} movida para x {}, y {}', movingBlocks.length > 1 ? translate('{} itens', movingBlocks.length) : movingBlocks[0], Math.round(b.x), Math.round(b.y)));
      return;
    }
    for (const k of moving) {
      const p = this.s.positions[k];
      p.x += dx;
      p.y += dy;
      if (!k.startsWith('enum:')) this.ctx.collab.notifyLocalTablePos(k, p.x, p.y);
    }
    this.recomputeEdges();
    this.ctx.doc.queueSaveLayout();
    this.ctx.render.scheduleRender();
    const p = this.s.positions[moving[0]];
    this.ctx.render.announce(translate('{} movida para x {}, y {}', moving.length > 1 ? translate('{} itens', moving.length) : moving[0].replace(/^enum:/, ''), Math.round(p.x), Math.round(p.y)));
  }

  // rastreia posição do mouse para soltar relações sobre colunas
  attachMouseTracking(): void {
    window.addEventListener('mousemove', (e) => { this.s.lastMouse = { x: e.clientX, y: e.clientY }; }, { signal: this.s.abort.signal });
  }
}
