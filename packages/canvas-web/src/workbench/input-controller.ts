/**
 * Ligação de eventos DOM, delegação de `data-act` e atalhos de teclado.
 */

import { CANVAS_EDIT, CONNECTIONS_PANE_ID, CONNECTIONS_UI, DRAFT, FK_PICK, GROUP_COLLAPSE_UI, JUNCTION_INPUT_ID, RAIL_SIDE, TOUCH_GESTURE } from '../constants';
import { CLIPBOARD_ACTIONS, TEXT_FIELD_YIELD_ACTIONS, catalog } from '../actions';
import { MINIMAP_H, MINIMAP_W } from '../minimap';
import { WorkbenchPart } from './part';
import { ActDispatcher } from './act-dispatcher';
import { isTextEntry } from './shared';

/** Direção de cada seta no mundo (y cresce para baixo). */
const ARROW_DIRECTION: Record<string, { x: number; y: number }> = {
  ArrowLeft: { x: -1, y: 0 },
  ArrowRight: { x: 1, y: 0 },
  ArrowUp: { x: 0, y: -1 },
  ArrowDown: { x: 0, y: 1 },
};

export class InputController extends WorkbenchPart {
  private readonly acts = new ActDispatcher(this.ctx);

  // ───────────────────────── eventos ─────────────────────────

  bind(): void {
    this.bindDelegatedClicks();
    this.ctx.bars.bind();
    this.bindMinimap();
    this.bindSurface();
    this.bindTouch();
    this.bindPanelResize();
    this.bindWindowKeys();
    this.bindEditor();
    this.bindInspector();
  }

  /** Cliques em qualquer `[data-act]` do workbench; fora de menus, fecha os menus. */
  private bindDelegatedClicks(): void {
    const wb = this.s.wb;
    wb.addEventListener('click', (e) => {
      const target = e.target as HTMLElement;
      const el = target.closest('[data-act]') as HTMLElement | null;
      if (!el) { if (!target.closest('.menu')) this.ctx.overlays.closeMenus(); return; }
      if (el.dataset.act === 'toggle-col' && target.tagName === 'INPUT') return;
      this.acts.handleAct(el.dataset.act!, el);
    });
  }

  /** Arrastar o retângulo do minimapa (os listeners de janela vêm antes dos do canvas). */
  private bindMinimap(): void {
    const mm = this.s.els['minimap'];
    mm.addEventListener('wheel', (e) => { e.stopPropagation(); e.preventDefault(); }, { passive: false });
    mm.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || !this.s.minimapXform || !this.s.minimapVpRect) return;
      e.stopPropagation();
      e.preventDefault();
      this.ctx.render.stopTween();
      const mr = mm.getBoundingClientRect();
      const mx = ((e.clientX - mr.left) / Math.max(1, mr.width)) * MINIMAP_W;
      const my = ((e.clientY - mr.top) / Math.max(1, mr.height)) * MINIMAP_H;
      const vr = this.s.minimapVpRect;
      const inside = mx >= vr.x && mx <= vr.x + vr.w && my >= vr.y && my <= vr.y + vr.h;
      const grabX = inside ? mx - (vr.x + vr.w * 0.5) : 0;
      const grabY = inside ? my - (vr.y + vr.h * 0.5) : 0;
      this.s.minimapDrag = { grabX, grabY };
      if (!inside) this.ctx.canvas.panFromMinimap(e.clientX, e.clientY, 0, 0);
    });
    window.addEventListener('mousemove', (e) => {
      if (!this.s.minimapDrag) return;
      this.ctx.canvas.panFromMinimap(e.clientX, e.clientY, this.s.minimapDrag.grabX, this.s.minimapDrag.grabY);
    }, { signal: this.s.abort.signal });
    window.addEventListener('mouseup', () => {
      if (!this.s.minimapDrag) return;
      this.s.minimapDrag = null;
      this.ctx.doc.queueSaveLayout();
    }, { signal: this.s.abort.signal });
  }

  /** Ponteiro, roda e menu de contexto das arestas no canvas; observa o tamanho. */
  private bindSurface(): void {
    const surf = this.s.els['surface'];
    surf.addEventListener('mousedown', (e) => {
      if (this.ctx.narrow.dismissOverlays()) return;
      this.ctx.canvas.onDown(e);
    });
    surf.addEventListener('contextmenu', (e) => {
      const hit = (e.target as Element).closest('[data-edge]') as HTMLElement | null;
      if (!hit) {
        this.ctx.contextMenu.onContextMenu(e);
        return;
      }
      e.preventDefault();
      this.ctx.canvas.selectEdge(hit);
      this.ctx.render.scheduleRender();
      this.ctx.overlays.closeMenus();
      const menu = document.createElement('div');
      menu.className = 'menu';
      menu.innerHTML = this.ctx.overlays.miHtml('ToggleEdgeStraight', 'Relação: reta/curva') + this.ctx.overlays.miHtml('ResetEdgeCurve', 'Relação: restaurar curva automática');
      this.s.wb.appendChild(menu);
      menu.style.left = `${Math.min(e.clientX, window.innerWidth - menu.offsetWidth - 8)}px`;
      menu.style.top = `${Math.min(e.clientY, window.innerHeight - menu.offsetHeight - 8)}px`;
    });
    const { signal } = this.s.abort;
    window.addEventListener('mousemove', (e) => this.ctx.canvas.onMove(e), { signal });
    window.addEventListener('mouseup', () => this.ctx.canvas.onUp(), { signal });
    surf.addEventListener('wheel', (e) => this.ctx.canvas.onWheel(e), { passive: false });
    this.s.resizeObserver = new ResizeObserver(() => this.ctx.render.scheduleRender());
    this.s.resizeObserver.observe(surf);
  }

  /**
   * Toque no canvas (#252): um dedo move, pinça dá zoom. Só captura o ponteiro após passar do
   * limiar de arrasto (ou ao tocar com um segundo dedo), para que toques rápidos em cartões
   * continuem disparando o clique normalmente.
   */
  private bindTouch(): void {
    const surf = this.s.els['surface'];
    const touches = new Map<number, { x: number; y: number }>();
    const origins = new Map<number, { x: number; y: number }>();
    const captured = new Set<number>();
    const isTouch = (e: PointerEvent) => e.pointerType === TOUCH_GESTURE.POINTER_TYPE;
    const capture = (id: number) => {
      if (captured.has(id)) return;
      captured.add(id);
      try { surf.setPointerCapture(id); } catch { /* ponteiro já solto */ }
    };
    surf.addEventListener('pointerdown', (e) => {
      if (!isTouch(e) || (e.target as Element).closest?.(TOUCH_GESTURE.IGNORE_SELECTOR)) return;
      if (this.ctx.narrow.dismissOverlays()) return;
      const pt = { x: e.clientX, y: e.clientY };
      touches.set(e.pointerId, pt);
      origins.set(e.pointerId, pt);
      if (touches.size >= 2) {
        for (const id of touches.keys()) capture(id);
      }
    });
    surf.addEventListener('pointermove', (e) => {
      if (!isTouch(e) || !touches.has(e.pointerId)) return;
      if (!captured.has(e.pointerId)) {
        const origin = origins.get(e.pointerId)!;
        if (Math.hypot(e.clientX - origin.x, e.clientY - origin.y) < TOUCH_GESTURE.DRAG_THRESHOLD_PX) return;
        capture(e.pointerId);
      }
      const before = [...touches.values()];
      touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
      this.ctx.canvas.touchCamera(before, [...touches.values()]);
    });
    const end = (e: PointerEvent) => {
      touches.delete(e.pointerId);
      origins.delete(e.pointerId);
      captured.delete(e.pointerId);
    };
    surf.addEventListener('pointerup', end);
    surf.addEventListener('pointercancel', end);
  }

  /** Alças de redimensionar painéis (ponteiro e setas). */
  private bindPanelResize(): void {
    const wb = this.s.wb;
    for (const handle of wb.querySelectorAll<HTMLButtonElement>('[data-resize]')) {
      const isLeft = handle.dataset.resize === 'left';
      // rail à direita: o layout é espelhado, então o painel cresce para o lado oposto do ponteiro
      const mirror = () => (this.s.prefs.railSide === RAIL_SIDE.RIGHT ? -1 : 1);
      const panel = () => this.s.els[isLeft ? (this.s.editorOpen ? 'editor' : 'sidebar') : 'inspector'];
      const resize = (el: HTMLElement, width: number) => {
        const scale = Number(getComputedStyle(el).zoom) || 1;
        el.style.width = `${width / scale}px`;
        this.ctx.render.scheduleRender();
      };
      handle.addEventListener('pointerdown', (e) => {
        if (e.button !== 0) return;
        const el = panel();
        const x = e.clientX;
        const width = el.getBoundingClientRect().width;
        const move = (move: PointerEvent) => resize(el, width + (move.clientX - x) * (isLeft ? 1 : -1) * mirror());
        handle.setPointerCapture(e.pointerId);
        handle.addEventListener('pointermove', move);
        handle.addEventListener('lostpointercapture', () => handle.removeEventListener('pointermove', move), { once: true });
      });
      handle.addEventListener('keydown', (e) => {
        if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
        e.preventDefault();
        e.stopPropagation();
        const el = panel();
        const grow = (e.key === 'ArrowRight') === isLeft === (mirror() === 1);
        resize(el, el.getBoundingClientRect().width + (grow ? 24 : -24));
      });
    }
  }

  private bindWindowKeys(): void {
    const { signal } = this.s.abort;
    window.addEventListener('keydown', (e) => this.onKey(e), { signal });
    // copiar/recortar/colar: eventos DOM (valem sem permissão e fora de contexto seguro)
    for (const type of [CANVAS_EDIT.EVENT_COPY, CANVAS_EDIT.EVENT_CUT, CANVAS_EDIT.EVENT_PASTE]) {
      document.addEventListener(type, (e) => this.ctx.edit.onClipboardEvent(e as ClipboardEvent), { signal });
    }
    window.addEventListener('beforeunload', (e) => {
      if (this.ctx.doc.isDirty()) {
        e.preventDefault();
        e.returnValue = '';
      }
    }, { signal });
    window.addEventListener(DRAFT.EVENT_PAGE_HIDE, () => this.ctx.drafts.flush(), { signal });
    window.addEventListener('keyup', (e) => {
      if (e.code === 'Space') { this.s.space = false; this.ctx.render.scheduleRender(); }
    }, { signal });
    window.addEventListener('focus', () => {
      if (!this.s.destroyed && this.ctx.render.leftPane() === CONNECTIONS_PANE_ID) {
        void this.ctx.connections.reload('focus');
      }
    }, { signal });
  }

  private bindEditor(): void {
    // editor DBML
    const ta = this.s.els['code'] as HTMLTextAreaElement;
    ta.addEventListener('input', () => {
      if (ta.value === this.s.source) return;
      if (this.ctx.collab.blockViewerEdit()) {
        ta.value = this.s.source;
        return;
      }
      this.ctx.history.pushHistory();
      this.ctx.doc.applyPatch(this.ctx.doc.fullReplace(ta.value));
      this.ctx.render.scheduleRender();
    });
    ta.addEventListener('scroll', () => this.ctx.editor.syncEditorScroll());
  }

  private bindInspector(): void {
    // inspector
    const insp = this.s.els['inspector'];
    insp.addEventListener('change', (e) => this.ctx.inspector.onInspectorChange(e.target as HTMLInputElement));
    insp.addEventListener('keydown', (e) => {
      const t = e.target as HTMLInputElement;
      if (t.dataset.act === 'toggle-col' && (e.key === 'Enter' || e.key === ' ')) {
        e.preventDefault(); e.stopPropagation();
        const col = t.dataset.col;
        this.acts.handleAct('toggle-col', t);
        (Array.from(insp.querySelectorAll<HTMLElement>('[data-act=toggle-col]')).find((row) => row.dataset.col === col))?.focus();
        return;
      }
      if (t.id === FK_PICK.INPUT_ID) { this.ctx.inspector.fkPickKey(e); return; }
      if (e.key === 'Escape' && t.dataset.act === FK_PICK.ACT_CHOOSE) { e.preventDefault(); e.stopPropagation(); this.ctx.inspector.cancelFkPick(); return; }
      if (t.id === JUNCTION_INPUT_ID) {
        if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); this.ctx.inspector.confirmJunction(); }
        else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); this.s.junctionDraft = null; this.ctx.inspector.renderInspector(); }
        return;
      }
      if (t.tagName !== 'INPUT') return;
      if (e.key === 'Enter') t.blur();
      else if (e.key === 'Escape') { t.value = t.dataset.orig || ''; t.blur(); this.ctx.overlays.closeMenus(); e.stopPropagation(); }
    });
    insp.addEventListener('focusin', (e) => this.ctx.inspector.suggest(e.target as HTMLInputElement));
    insp.addEventListener('input', (e) => {
      const t = e.target as HTMLInputElement;
      if (t.id === FK_PICK.INPUT_ID) this.ctx.inspector.filterFkPick(t);
      else this.ctx.inspector.suggest(t);
    });
    insp.addEventListener('focusout', () => setTimeout(() => this.s.wb.querySelectorAll('.suggest').forEach((n) => n.remove()), 120));
  }

  private keyOf(e: KeyboardEvent): string {
    let k = e.key.toLowerCase();
    if (e.code.startsWith('Digit')) k = e.code.slice(5);
    else if (e.code === 'Minus') k = '-';
    else if (e.code === 'Equal') k = '=';
    else if (e.code === 'Slash') k = '/';
    if (k === 'backspace') k = 'delete';
    if (k === 'arrowup') k = 'up';
    if (k === 'arrowdown') k = 'down';
    const mods = [(e.ctrlKey || e.metaKey) && 'ctrl', e.altKey && 'alt', e.shiftKey && 'shift'].filter(Boolean);
    return [...mods, k].join('-');
  }

  /** Setas com o foco no canvas movem as tabelas selecionadas (8 unidades; com Shift, 1). */
  private moveSelectionByArrow(e: KeyboardEvent, ae: HTMLElement | null, typing: boolean): boolean {
    const dir = ARROW_DIRECTION[e.key];
    if (!dir || typing || e.ctrlKey || e.metaKey || e.altKey || this.ctx.edit.modalOpen()) return false;
    if (!this.s.selection.length && !this.s.selectedBlocks.length) return false;
    if (ae && ae !== document.body && !this.s.els['surface'].contains(ae)) return false;
    const step = e.shiftKey ? CANVAS_EDIT.MOVE_STEP_FINE : CANVAS_EDIT.MOVE_STEP;
    e.preventDefault();
    this.ctx.edit.moveSelection(dir.x * step, dir.y * step);
    return true;
  }

  private onKey(e: KeyboardEvent): void {
    const ae = document.activeElement as HTMLElement | null;
    const typing = isTextEntry(ae);
    if (e.code === 'Space' && !typing && !this.s.paletteOpen && !this.s.quickSearchOpen && ae?.tagName !== 'BUTTON') {
      if (!this.s.space) { this.s.space = true; this.ctx.render.scheduleRender(); }
      e.preventDefault();
      return;
    }
    if ((this.s.paletteOpen || this.s.quickSearchOpen) && e.key !== 'Escape') return;
    if (this.s.selectedRef && !typing && !this.s.shortcutsOpen && !e.ctrlKey && !e.metaKey && !e.altKey && ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) {
      const step = e.shiftKey ? CANVAS_EDIT.MOVE_STEP_FINE : CANVAS_EDIT.MOVE_STEP;
      this.ctx.history.pushHistory();
      this.ctx.canvas.moveEdge(e.key === 'ArrowLeft' ? -step : e.key === 'ArrowRight' ? step : 0, e.key === 'ArrowUp' ? -step : e.key === 'ArrowDown' ? step : 0);
      this.ctx.doc.queueSaveLayout();
      this.ctx.render.scheduleRender();
      e.preventDefault();
      return;
    }
    const focusedCard = !typing && !e.ctrlKey && !e.metaKey && !e.altKey && !this.s.shortcutsOpen
      ? ae?.closest<HTMLElement>('.card') ?? null
      : null;
    if (focusedCard && this.ctx.canvas.cardKey(focusedCard, e)) {
      e.preventDefault();
      return;
    }
    // bloco de grupo recolhido focado: Enter expande, setas movem
    const focusedBlock = !typing && !e.ctrlKey && !e.metaKey && !e.altKey && !this.s.shortcutsOpen
      ? ae?.closest<HTMLElement>('[data-block]') ?? null
      : null;
    if (focusedBlock && this.ctx.canvas.blockKey(focusedBlock, e)) {
      e.preventDefault();
      return;
    }
    // Enter no canvas com blocos selecionados: expande-os
    if (e.key === GROUP_COLLAPSE_UI.KEY_EXPAND && !typing && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey &&
      this.s.selectedBlocks.length && !this.ctx.edit.modalOpen() &&
      (!ae || ae === document.body || this.s.els['surface'].contains(ae)) && this.ctx.groups.expandSelectedBlocks()) {
      e.preventDefault();
      return;
    }
    if (this.moveSelectionByArrow(e, ae, typing)) return;
    const modalOpen = this.ctx.edit.modalOpen();
    // tecla Menu / Shift+F10: menu de contexto da tabela (ou do fundo) pelo teclado
    if (!typing && !modalOpen && (e.key === CANVAS_EDIT.KEY_CONTEXT_MENU || (e.shiftKey && e.key === CANVAS_EDIT.KEY_F10))) {
      e.preventDefault();
      this.ctx.contextMenu.openAtSelection();
      return;
    }
    const key = this.keyOf(e);
    if (key === 'ctrl-f' && !modalOpen && this.ctx.connections.isPanelFocused()) {
      e.preventDefault();
      this.ctx.overlays.closeMenus();
      this.s.connectionsSearchOpen = true;
      this.ctx.sidebar.renderSidebar();
      this.s.els['sidebar'].querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`)?.focus();
      return;
    }
    if (key === 'ctrl-p') {
      e.preventDefault();
      this.ctx.overlays.closeMenus();
      this.ctx.overlays.openQuickSearch();
      return;
    }
    const entry = catalog().find((a) => a.key === key || (a.id === 'DeleteSelection' && key === 'delete'));
    if (!entry || !entry.key) {
      if (e.key === 'Escape' && modalOpen) this.ctx.overlays.closeModal();
      return;
    }
    if (entry.context === 'Canvas' && (typing || modalOpen)) {
      if (entry.id === 'Deselect' && modalOpen) this.ctx.overlays.closeModal();
      return;
    }
    // copiar/recortar/colar/duplicar/selecionar tudo nunca roubam as teclas de um campo de texto ou do editor
    if (TEXT_FIELD_YIELD_ACTIONS.includes(entry.id)) {
      if (typing || modalOpen) return;
      // Ctrl+C/X/V seguem para o evento DOM `copy`/`cut`/`paste`: sem `preventDefault` aqui
      if (CLIPBOARD_ACTIONS.includes(entry.id)) return;
    }
    // Alt+Up/Down só valem dentro do editor DBML
    if ((entry.id === 'MoveLineUp' || entry.id === 'MoveLineDown') && ae !== this.s.els['code']) return;
    e.preventDefault();
    this.ctx.overlays.closeMenus();
    if (entry.id === 'Deselect' && modalOpen) { this.ctx.overlays.closeModal(); return; }
    this.ctx.actions.runAction(entry.id);
  }
}
