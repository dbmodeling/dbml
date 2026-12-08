/**
 * Modo Comparar com o git HEAD: ciclo de vida, layout dos fantasmas e foco nos itens.
 */

import { DIFF_PANE_ID } from '../constants';
import { t } from '../i18n';
import { DIFF_OFF, diffErrorMessageKey, loadDiff, refreshDiff } from '../diff/state';
import { cameraFor, focusRect, type FocusContext } from '../diff/focus';
import { ghostRects, occupiedRects, placeGhosts, type Rect } from '../diff/layout';
import type { DiffView } from '../diff/model';
import { ghostSlots } from '../diff/render';
import type { Pt } from './state';
import { WorkbenchPart } from './part';

export class DiffController extends WorkbenchPart {
  // ───────────────────────── modo Comparar (diff com o git HEAD) ─────────────────────────

  toggleDiff(): void {
    if (this.s.diff.status === 'off') this.startDiff();
    else this.exitDiff();
  }

  /** Liga o modo: abre o painel de resumo, pede a base ao host e calcula o diff (somente leitura). */
  startDiff(): void {
    if (this.s.pane !== DIFF_PANE_ID) this.s.diffPrevPane = this.s.pane;
    this.s.pane = DIFF_PANE_ID;
    this.s.prefs.sidebar = true;
    this.s.editorOpen = false;
    this.s.diff = { status: 'loading' };
    const seq = ++this.s.diffSeq;
    this.s.diffHead = this.s.source;
    this.ctx.render.renderAll();
    void loadDiff(this.s.transport, this.s.wasm, this.s.source, this.s.documentId).then((state) => {
      if (this.s.destroyed || seq !== this.s.diffSeq || this.s.diff.status === 'off') return;
      this.s.diff = state;
      this.s.diffHead = this.s.source;
      // o texto pode ter mudado enquanto a base chegava
      this.syncDiff();
      this.ctx.render.announce(state.status === 'error' ? t(diffErrorMessageKey(state.code)) : t('Comparar com o git HEAD'));
      this.ctx.render.renderAll();
    });
  }

  exitDiff(): void {
    if (this.s.diff.status === 'off') return;
    this.s.diffSeq++;
    this.s.diff = DIFF_OFF;
    this.s.diffGhostPositions = {};
    if (this.s.pane === DIFF_PANE_ID) this.s.pane = this.s.diffPrevPane;
    this.ctx.render.renderAll();
  }

  /** Recalcula o diff contra a base guardada quando o texto mudou (sem nova consulta ao git). */
  syncDiff(): void {
    if (this.s.diff.status !== 'ready' || this.s.diffHead === this.s.source) return;
    this.s.diffHead = this.s.source;
    this.s.diff = refreshDiff(this.s.diff, this.s.wasm, this.s.source);
  }

  /** Posições dos cartões fantasma: espaço livre fora dos cartões e enums do head. */
  ghostLayout(view: DiffView): Record<string, Pt> {
    const occupied: Rect[] = occupiedRects(this.s.schema.tables, this.s.positions, view);
    for (const ev of this.s.scene?.enums ?? []) {
      const p = this.s.positions[`enum:${ev.name}`] || { x: ev.x, y: ev.y };
      occupied.push({ x: p.x, y: p.y, w: ev.w, h: ev.h });
    }
    this.s.diffGhostPositions = placeGhosts(occupied, ghostSlots(view));
    return this.s.diffGhostPositions;
  }

  /** Retângulos dos cartões fantasma enquanto o modo Comparar está pronto (fit e minimapa os incluem). */
  diffGhostRects(): Rect[] {
    if (this.s.diff.status !== 'ready') return [];
    return ghostRects(ghostSlots(this.s.diff.view), this.ghostLayout(this.s.diff.view));
  }

  /** Clique no resumo: seleciona (quando existe no head) e leva a câmera até o item. */
  focusDiffItem(id: string): void {
    if (this.s.diff.status !== 'ready') return;
    const view = this.s.diff.view;
    const item = view.items.find((i) => i.id === id);
    if (!item) return;
    const enumRects = new Map<string, Rect>();
    for (const ev of this.s.scene?.enums ?? []) {
      const p = this.s.positions[`enum:${ev.name}`] || { x: ev.x, y: ev.y };
      enumRects.set(ev.name, { x: p.x, y: p.y, w: ev.w, h: ev.h });
    }
    const ctx: FocusContext = {
      view,
      tables: this.s.schema.tables,
      positions: this.s.positions,
      ghostPositions: this.ghostLayout(view),
      enumRects,
    };
    const rect = focusRect(item, ctx);
    if (!rect) return;
    const target = item.target;
    this.s.selection = target.kind === 'table' && !target.removed ? [target.name] : [];
    this.s.selectedEnum = target.kind === 'enum' && !target.removed ? target.name : null;
    this.s.selectedRef = null;
    this.s.highlightedColumn = null;
    if (this.s.selection.length) this.s.top = this.s.selection[0];
    this.ctx.render.renderAll();
    const r = this.s.els['surface'].getBoundingClientRect();
    const cam = cameraFor(rect, { x: r.width, y: r.height }, this.s.zoom);
    this.ctx.render.glide(() => {
      this.s.zoom = cam.zoom;
      this.s.pan = cam.pan;
    });
  }
}
