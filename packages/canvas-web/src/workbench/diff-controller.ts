/**
 * Modo Comparar, com o git HEAD ou com um banco: ciclo de vida, layout dos fantasmas, foco nos
 * itens, migração SQL e "Trazer para o modelo".
 */

import { copyText } from '../clipboard';
import { DIFF_PANE_ID, MIGRATION_DIRECTION, MIGRATION_FILE } from '../constants';
import { t } from '../i18n';
import { generateMigration, migrationScript, type MigrationState } from '../diff/migration';
import { DIFF_OFF, diffErrorMessageKey, diffFromBase, loadDiff, refreshDiff, type DatabaseSource } from '../diff/state';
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
    this.showPanel();
    this.s.diff = { status: 'loading' };
    this.ctx.doc.refreshDetail();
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
      if (this.s.migrationPending) this.openMigration();
      this.ctx.render.renderAll();
    });
  }

  /** Compara com um banco já lido: `base` é o DBML do catálogo. */
  startDatabaseDiff(base: string, database: DatabaseSource): void {
    this.showPanel();
    this.s.diffSeq++;
    this.s.migrationPending = false;
    this.s.diffHead = this.s.source;
    this.s.diff = diffFromBase(this.s.wasm, base, this.s.source, database);
    this.ctx.doc.refreshDetail();
    this.ctx.render.announce(this.s.diff.status === 'error' ? t(diffErrorMessageKey(this.s.diff.code)) : t('Comparar com o banco'));
    this.ctx.render.renderAll();
  }

  private showPanel(): void {
    if (this.s.pane !== DIFF_PANE_ID) this.s.diffPrevPane = this.s.pane;
    this.s.pane = DIFF_PANE_ID;
    this.s.prefs.sidebar = true;
    this.s.editorOpen = false;
    this.s.migration = null;
  }

  /** Refaz uma comparação que falhou, com a mesma origem. */
  retryDiff(): void {
    const { diff } = this.s;
    if (diff.status === 'error' && diff.database && diff.base !== undefined) this.startDatabaseDiff(diff.base, diff.database);
    else this.startDiff();
  }

  exitDiff(): void {
    if (this.s.diff.status === 'off') return;
    this.s.migration = null;
    this.s.migrationPending = false;
    this.s.diffSeq++;
    this.s.diff = DIFF_OFF;
    this.ctx.doc.refreshDetail();
    this.s.diffGhostPositions = {};
    if (this.s.pane === DIFF_PANE_ID) this.s.pane = this.s.diffPrevPane;
    this.ctx.render.renderAll();
  }

  /** Recalcula o diff contra a base guardada quando o texto mudou (sem nova consulta ao git). */
  syncDiff(): void {
    if (this.s.diff.status !== 'ready' || this.s.diffHead === this.s.source) return;
    this.s.diffHead = this.s.source;
    const previous = this.s.diff;
    this.s.diff = refreshDiff(previous, this.s.wasm, this.s.source);
    // Sem um resultado novo, o texto está inválido: digitação em curso.
    this.refreshMigration(this.s.diff === previous);
  }

  // ───────────────────────── migração SQL ─────────────────────────

  /** Abre o preview da migração; fora do modo Comparar, compara antes com o git HEAD. */
  openMigration(): void {
    if (this.s.diff.status !== 'ready') {
      this.s.migrationPending = this.s.diff.status !== 'error';
      if (this.s.diff.status === 'off') this.startDiff();
      return;
    }
    this.s.migrationPending = false;
    this.setMigration({ dialect: this.s.diff.database?.dialect ?? this.s.migrationDialect, direction: MIGRATION_DIRECTION.UP, renames: [] });
  }

  closeMigration(): void {
    this.s.migration = null;
    this.ctx.render.renderAll();
  }

  updateMigration(change: Partial<Omit<MigrationState, 'outcome'>>): void {
    if (!this.s.migration) return;
    if (change.dialect) this.s.migrationDialect = change.dialect;
    this.setMigration({ ...this.s.migration, ...change });
  }

  /** Declara (ou desfaz) que uma remoção e uma criação são uma renomeação. */
  toggleRename(hint: string): void {
    const renames = this.s.migration?.renames ?? [];
    this.updateMigration({ renames: renames.includes(hint) ? renames.filter((r) => r !== hint) : [...renames, hint] });
  }

  private setMigration(choice: Omit<MigrationState, 'outcome'>): void {
    if (this.s.diff.status !== 'ready') return;
    const { base, database } = this.s.diff;
    this.s.migration = { ...choice, outcome: generateMigration(this.s.wasm, base, this.s.source, choice, database) };
    this.ctx.render.renderAll();
  }

  /** O texto mudou com o preview aberto: gera de novo; uma dica que não vale mais é descartada. */
  private refreshMigration(headInvalid: boolean): void {
    const current = this.s.migration;
    if (!current || this.s.diff.status !== 'ready') return;
    const { base, database } = this.s.diff;
    const generate = (renames: string[]): MigrationState => {
      const choice = { ...current, renames };
      return { ...choice, outcome: generateMigration(this.s.wasm, base, this.s.source, choice, database) };
    };
    const next = generate(current.renames);
    this.s.migration = next.outcome.ok || headInvalid || !current.renames.length ? next : generate([]);
  }

  async copyMigration(): Promise<void> {
    if (!this.s.migration) return;
    const copied = await copyText(migrationScript(this.s.migration));
    this.ctx.chrome.toast(t(copied ? 'Script copiado' : 'Não foi possível copiar o script'));
  }

  async saveMigration(): Promise<void> {
    const migration = this.s.migration;
    if (!migration || !this.s.transport.exportFile) return;
    const name = `${MIGRATION_FILE.PREFIX}.${migration.dialect}.${migration.direction}.${MIGRATION_FILE.EXTENSION}`;
    try {
      await this.s.transport.exportFile(name, migrationScript(migration), false);
    } catch (e) {
      console.error('Migration export failed:', e);
      this.ctx.chrome.toast(t('Não foi possível exportar {}. Tente outro nome ou outra pasta.', 'SQL'));
    }
  }

  // ───────────────────────── trazer do banco para o modelo ─────────────────────────

  /** Aplica no DBML a mudança de um item (ou todas, sem `id`) como está no banco; um só undo. */
  bringToModel(id?: string): void {
    if (this.s.diff.status !== 'ready' || !this.s.diff.database || !this.s.wasm?.bring_to_model) return;
    if (this.ctx.collab.blockViewerEdit()) return;
    const { view } = this.s.diff;
    const changes = id === undefined ? view.diff : view.changes.get(id);
    if (!changes) return;
    try {
      const next = this.s.wasm.bring_to_model(this.s.source, changes);
      if (next === this.s.source) {
        this.ctx.chrome.toast(t('Não foi possível trazer esta mudança sozinha. Traga antes a tabela ou a coluna de que ela depende.'));
        return;
      }
      this.ctx.history.pushHistory();
      this.ctx.doc.applyPatch(this.ctx.doc.fullReplace(next));
      this.ctx.render.renderAll();
      this.ctx.chrome.toast(t('Modelo atualizado a partir do banco'));
    } catch (e) {
      console.error('Bring to model failed:', e);
      this.ctx.chrome.toast(t('Não foi possível atualizar o modelo.'));
    }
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
