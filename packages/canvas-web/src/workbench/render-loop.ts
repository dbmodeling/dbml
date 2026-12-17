/**
 * Laço de render por regiões sujas (`Dirty.*`), câmera, efeitos de transição e anúncios para leitores de tela.
 */

import { edgeKey, qualifiedTableName } from '../types';
import { RAIL_SIDE } from '../constants';
import { CARD_W } from '../glass';
import { t, t as translate } from '../i18n';
import { MOTION, cssQ, easeOut, lerp, noMotion } from '../motion';
import { Dirty } from './shared';
import type { Pane } from './state';
import { WorkbenchPart } from './part';

export class RenderLoop extends WorkbenchPart {
  // ───────────────────────── movimento ─────────────────────────

  fxStart(sel: string, cls: string, dur: number = MOTION.base): void {
    if (noMotion()) return;
    this.s.fx = this.s.fx.filter((f) => f.sel !== sel || f.cls !== cls);
    this.s.fx.push({ sel, cls, t0: performance.now(), dur });
  }

  /** Reaplica os efeitos ativos nos elementos recém-recriados; os vencidos saem. */
  applyFx(): void {
    if (!this.s.fx.length) return;
    const now = performance.now();
    const all = (sel: string) => { try { return Array.from(this.s.wb.querySelectorAll<HTMLElement>(sel)); } catch { return []; } };
    this.s.fx = this.s.fx.filter((f) => {
      const live = now - f.t0 < f.dur;
      for (const el of all(f.sel)) {
        el.classList.toggle(f.cls, live);
        if (live) {
          el.style.setProperty('--fx-dur', `${f.dur}ms`);
          el.style.setProperty('--fx-delay', `-${Math.round(now - f.t0)}ms`);
        }
      }
      return live;
    });
  }

  /** Mostra/oculta um painel deslizando; `side` é a margem que recolhe (painéis) ou nenhum (flutuantes). */
  setShown(el: HTMLElement, show: boolean, display: string, side: 'Left' | 'Right' | null): void {
    // com o rail à direita o layout é espelhado: o painel recolhe pela margem do lado oposto
    if (side && this.s.prefs.railSide === RAIL_SIDE.RIGHT) side = side === 'Left' ? 'Right' : 'Left';
    const was = this.s.shown.get(el);
    this.s.shown.set(el, show);
    if (was === undefined || noMotion()) { el.style.display = show ? display : 'none'; return; }
    if (was === show) return;
    el.getAnimations().forEach((a) => a.cancel());
    if (show) el.style.display = display;
    const w = parseFloat(getComputedStyle(el).width) || 0;
    const hidden: Keyframe = side ? { [`margin${side}`]: `-${w}px`, opacity: 0 } : { opacity: 0, transform: 'translateY(8px)' };
    const a = el.animate(show ? [hidden, {}] : [{}, hidden], { duration: MOTION.slow, easing: 'cubic-bezier(.2,.8,.2,1)' });
    if (!show) a.onfinish = () => { if (this.s.shown.get(el) === false) el.style.display = 'none'; };
  }

  stopTween(): void {
    if (this.s.tweenRaf !== null) cancelAnimationFrame(this.s.tweenRaf);
    this.s.tweenRaf = null;
  }

  /** Interpola no canvas (só mundo e ilhas: o chrome não muda durante o movimento). */
  private tween(step: (k: number) => void, done: () => void): void {
    this.stopTween();
    if (noMotion()) { step(1); done(); this.scheduleRender(); return; }
    const t0 = performance.now();
    const tick = (now: number) => {
      const k = Math.min(1, (now - t0) / MOTION.slow);
      step(easeOut(k));
      if (k < 1) {
        this.ctx.world.renderWorld();
        this.ctx.chrome.renderIslands();
        this.s.tweenRaf = requestAnimationFrame(tick);
      } else {
        this.s.tweenRaf = null;
        done();
        this.scheduleRender();
      }
    };
    this.s.tweenRaf = requestAnimationFrame(tick);
  }

  /** Aplica `change` (que altera zoom/pan/posições) e desliza do estado anterior até o novo. */
  glide(change: () => void): void {
    const z0 = this.s.zoom, p0 = { ...this.s.pan }, from = this.ctx.history.clonePositions();
    change();
    const z1 = this.s.zoom, p1 = { ...this.s.pan }, to = this.s.positions;
    const moved = Object.keys(to).filter((k) => from[k] && (from[k].x !== to[k].x || from[k].y !== to[k].y));
    if (!moved.length && z0 === z1 && p0.x === p1.x && p0.y === p1.y) { this.scheduleRender(); return; }
    this.tween(
      (k) => {
        this.s.zoom = lerp(z0, z1, k);
        this.s.pan = { x: lerp(p0.x, p1.x, k), y: lerp(p0.y, p1.y, k) };
        if (moved.length) {
          const cur = { ...to };
          for (const n of moved) cur[n] = { x: lerp(from[n].x, to[n].x, k), y: lerp(from[n].y, to[n].y, k) };
          this.s.positions = cur;
          this.ctx.canvas.recomputeEdges();
        }
      },
      () => {
        this.s.positions = to;
        if (moved.length) { this.ctx.canvas.recomputeEdges(); this.ctx.doc.queueSaveLayout(); }
        this.ctx.sessions.scheduleSessionSave();
      }
    );
  }

  /** Compara com o render anterior e dispara os efeitos do que mudou (antes de recriar o DOM). */
  private detectFx(): void {
    const tables = new Set(this.s.schema.tables.map((t) => qualifiedTableName(t)));
    const edges = new Set((this.s.scene?.edges || []).map((e) => edgeKey(e)));
    const sel = new Set(this.s.selection);
    const insp = [...this.s.selection, this.s.selectedEnum || '', this.s.selectedRef ? edgeKey(this.s.selectedRef) : ''].join('|');
    const pane = String(this.leftPane());
    const prev = this.s.seen;
    this.s.seen = { title: this.s.title, tables, edges, sel, insp, pane };
    if (!prev || noMotion()) return;
    const q = cssQ;
    if (prev.title !== this.s.title || prev.tables.size === 0) {
      // outro arquivo (ou primeira carga): o diagrama inteiro entra de uma vez
      this.fxStart('#world > *', 'fx-fade', MOTION.slow);
    } else {
      const added = [...tables].filter((n) => !prev.tables.has(n));
      const removed = [...prev.tables].filter((n) => !tables.has(n));
      // 1 saiu + 1 entrou = renomear: não pisca
      if (!(added.length === 1 && removed.length === 1)) {
        for (const n of added) this.fxStart(`.card[data-table="${q(n)}"]`, 'fx-pop');
        for (const n of removed) {
          const old = this.s.els['world'].querySelector<HTMLElement>(`.card[data-table="${q(n)}"]`);
          if (!old) continue;
          const node = old.cloneNode(true) as HTMLElement;
          node.removeAttribute('data-table');
          node.classList.add('fx-out');
          this.s.ghosts.push({ node, t0: performance.now() });
          window.setTimeout(() => this.scheduleRender(), MOTION.base + 20); // tira o clone do DOM
        }
      }
      for (const k of edges) if (!prev.edges.has(k)) this.fxStart(`path.edge[data-ek="${q(k)}"]`, 'fx-fade', MOTION.slow);
    }
    let selChanged = sel.size !== prev.sel.size;
    for (const n of sel) {
      if (prev.sel.has(n)) continue;
      selChanged = true;
      this.fxStart(`.card[data-table="${q(n)}"]`, 'fx-sel', MOTION.slow);
      this.fxStart(`.trow.on[data-table="${q(n)}"]`, 'fx-row');
    }
    if (selChanged) this.fxStart('svg.edges path.halo', 'fx-fade');
    if (prev.insp !== insp) this.fxStart('#inspector > *', 'fx-in');
    if (prev.pane !== pane) this.fxStart('#sidebar > *', 'fx-in');
  }

  // ───────────────────────── renderização ─────────────────────────

  /** Marca regiões específicas para reconstrução no próximo quadro (`Dirty.*`, #108). */
  invalidate(mask: number): void {
    if (this.s.destroyed) return;
    this.s.dirtyMask |= mask;
    this.requestFrame();
  }

  /** Pedido de render completo (cromo + mundo); vence qualquer pedido só de câmera do mesmo quadro. */
  scheduleRender(): void {
    this.invalidate(Dirty.All);
  }

  /** Pan: muda só o transform do mundo e o fundo em grade, sem refazer o DOM (#108). */
  scheduleCamera(): void {
    this.invalidate(Dirty.Camera);
  }

  private requestFrame(): void {
    if (this.s.raf !== null) return;
    this.s.raf = requestAnimationFrame(() => {
      this.s.raf = null;
      const mask = this.s.dirtyMask;
      this.s.dirtyMask = 0;
      if (mask === 0) return;
      if (mask === Dirty.Camera) {
        this.applyCamera();
      } else {
        this.renderAll(mask);
      }
    });
  }

  applyCamera(): void {
    this.s.els['world'].style.transform = `translate(${this.s.pan.x}px, ${this.s.pan.y}px) scale(${this.s.zoom})`;
    this.s.els['surface'].style.backgroundPosition = `${this.s.pan.x}px ${this.s.pan.y}px`;
    this.ctx.world.renderMinimap();
    this.ctx.collab.renderOverlay();
  }

  renderAll(mask: number = Dirty.All): void {
    const wantsWorld = (mask & Dirty.World) !== 0;
    const wantsChrome = (mask & Dirty.Chrome) !== 0;
    if (wantsWorld && this.s.edgesDirty) this.ctx.canvas.recomputeEdges();
    if (wantsWorld || wantsChrome) this.detectFx();
    // chrome primeiro: o ajuste à tela depende da largura que os painéis deixam ao canvas
    if (wantsChrome) this.renderChrome(mask);
    if (!wantsWorld) {
      if ((mask & Dirty.Camera) !== 0) this.applyCamera();
      return;
    }
    const { width, height } = this.s.els['surface'].getBoundingClientRect();
    const previous = this.s.viewport;
    this.s.viewport = width > 0 && height > 0 ? { x: width, y: height } : null;
    if (this.s.needsFit && this.s.scene) {
      this.ctx.canvas.fit();
      if (this.s.els['surface'].getBoundingClientRect().width > 0) this.s.needsFit = false;
      this.ctx.chrome.renderIslands();
      this.ctx.chrome.renderStatus();
    } else if (previous && this.s.viewport && (width !== previous.x || height !== previous.y)) {
      const dx = (width - previous.x) / 2;
      const dy = (height - previous.y) / 2;
      this.s.pan.x += dx;
      this.s.pan.y += dy;
      const selected = this.s.scene?.tables.find((table) => table.name === this.s.selection[0]);
      const pos = selected && (this.s.positions[selected.name] || selected);
      if (selected && pos) {
        const x = this.s.pan.x + (pos.x + CARD_W / 2) * this.s.zoom;
        const y = this.s.pan.y + (pos.y + selected.h / 2) * this.s.zoom;
        const insetX = Math.min((CARD_W / 2) * this.s.zoom + 12, width / 2);
        const insetY = Math.min((selected.h / 2) * this.s.zoom + 12, height / 2);
        this.s.pan.x += Math.max(insetX, Math.min(x, width - insetX)) - x;
        this.s.pan.y += Math.max(insetY, Math.min(y, height - insetY)) - y;
      }
      this.ctx.sessions.scheduleSessionSave();
    }
    this.ctx.world.renderWorld();
    this.ctx.collab.renderOverlay();
  }

  renderChrome(mask: number = Dirty.Chrome): void {
    if (mask & Dirty.Theme) {
      this.ctx.chrome.applyTheme();
      this.s.els['empty'].querySelectorAll<HTMLElement>('[data-i18n]').forEach((el) => { el.textContent = t(el.dataset.i18n!); });
    }
    if (mask & Dirty.Titlebar) this.ctx.chrome.renderTitlebar();
    if (mask & Dirty.Rails) this.ctx.chrome.renderRails();
    if (mask & Dirty.Sidebar) this.ctx.sidebar.renderSidebar();
    if (mask & Dirty.Editor) this.ctx.editor.renderEditor();
    if (mask & Dirty.Inspector) this.ctx.inspector.renderInspector();
    if (mask & Dirty.Islands) this.ctx.chrome.renderIslands();
    if (mask & Dirty.Status) this.ctx.chrome.renderStatus();
    if (mask & (Dirty.Sidebar | Dirty.Editor | Dirty.Inspector | Dirty.Titlebar | Dirty.Theme)) {
      const left = this.leftPane();
      this.setShown(this.s.els['editor'], left === 'dbml', 'flex', 'Left');
      this.setShown(this.s.els['sidebar'], !!left && left !== 'dbml', 'flex', 'Left');
      const leftResize = this.s.wb.querySelector<HTMLButtonElement>('[data-resize=left]')!;
      const rightResize = this.s.wb.querySelector<HTMLButtonElement>('[data-resize=right]')!;
      // modo estreito: os painéis ficam por cima do diagrama, sem alça de redimensionar (#252)
      leftResize.hidden = !left || this.s.narrow;
      rightResize.hidden = !this.inspectorVisible() || this.s.narrow;
      leftResize.setAttribute('aria-label', t('Redimensionar painel esquerdo'));
      rightResize.setAttribute('aria-label', t('Redimensionar inspetor'));
      this.s.els['empty'].style.display = this.s.schema.tables.length === 0 && this.s.enums.length === 0 ? 'flex' : 'none';
    }
    if (mask & Dirty.Legend) this.ctx.world.renderLegend();
    if (mask & (Dirty.Sidebar | Dirty.Inspector | Dirty.Titlebar)) this.applyFx();
  }

  /** Texto para leitores de tela (região `aria-live` polida); só repete se o texto mudar. */
  announce(msg: string): void {
    const live = this.s.els['live'];
    if (live && live.textContent !== msg) live.textContent = msg;
  }

  announceSelection(): void {
    const names = [...this.s.selection, ...this.s.selectedBlocks, ...(this.s.selectedEnum ? [this.s.selectedEnum] : [])];
    const signature = names.join('\u0000');
    if (signature === this.s.announcedSelection) return;
    this.s.announcedSelection = signature;
    if (!names.length) return;
    this.announce(names.length === 1
      ? translate('{} selecionada', names[0])
      : translate('{} itens selecionados', names.length));
  }

  leftPane(): Pane | 'dbml' | null {
    return this.s.editorOpen ? 'dbml' : this.s.prefs.sidebar ? this.s.pane : null;
  }

  inspectorVisible(): boolean {
    const none = this.s.selection.length === 0 && !this.s.selectedRef && !this.s.selectedEnum;
    return this.s.prefs.inspector && !(this.s.prefs.autoHide && none);
  }
}
