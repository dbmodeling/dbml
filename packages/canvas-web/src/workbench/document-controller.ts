/**
 * Documento DBML: análise/cena via Wasm, patches textuais, autosave e layout (`DocumentController`) e histórico de desfazer/refazer (`HistoryStack`).
 */

import {
  CONNECTIONS_PANE_ID,
  FREE_SPOT,
  MAX_WASM_RECOVERY_ATTEMPTS,
  SAMPLE_DOC_NAME,
  VIRTUAL_SAMPLE_DOC_ID,
} from '../constants';
import { SAMPLE_DBML } from '../sample-dbml';
import { findFreeSpot, type Box } from '../view-defaults';
import {
  Command,
  Diagnostic,
  DocumentMetadata,
  SidecarLayout,
  WasmSession,
  TextPatch,
  qualifiedTableName,
} from '../types';
import { CARD_W, cardH } from '../glass';
import { collapsedGroupNames, grownCollapsedGroups, renamedGroupPair, renameGroupEntry, withGroupCollapsed, type GroupLayoutMap } from '../group-collapse';
import { CANVAS_EDIT } from '../constants';
import { parseDetail, renameDetail, toSidecarDetail, type DetailConfig } from '../card-detail';
import { ActionId, COLUMN_PRESET_ACTIONS } from '../actions';
import { isPublicDemo } from '../demo-mode';
import { diagnosticMessage, t, t as translate } from '../i18n';
import { isFatalWasmError, errorMessage } from './shared';
import type { Pt, Snapshot } from './state';
import { WorkbenchPart } from './part';

export class DocumentController extends WorkbenchPart {
  /** Documento recém-aberto: grupo com o mesmo nome no documento anterior não conta como "cresceu". */
  private freshDocument = false;

  // ───────────────────────── documento / análise ─────────────────────────

  setDocument(
    source: string,
    layout?: SidecarLayout,
    meta?: DocumentMetadata
  ): void {
    const incomingVirtual = meta?.documentId === VIRTUAL_SAMPLE_DOC_ID;
    const documentChanged = meta?.documentId
      ? meta.documentId !== this.s.documentId
      : !!(meta?.title && meta.title !== this.s.title);
    const pending = !this.s.virtualSample && (this.s.source !== this.s.hostSource || this.s.patchError !== null);
    if (pending && (documentChanged || source !== this.s.source)) {
      if (!documentChanged && source === this.s.hostSource && meta?.saved && this.s.patchError) {
        this.scheduleAutosave();
      }
      if (documentChanged || source !== this.s.hostSource) {
        this.ctx.chrome.toast(t('O documento mudou fora desta tela. Exporte suas alterações antes de recarregar.'));
      }
      return;
    }
    this.s.virtualSample = incomingVirtual;
    if (!documentChanged && source === this.s.source && meta?.saved) this.s.patchError = null;
    if (meta?.documentId) this.s.documentId = meta.documentId;
    else if (!incomingVirtual && this.s.documentId === VIRTUAL_SAMPLE_DOC_ID) this.s.documentId = undefined;
    if (meta?.autosave !== undefined) this.s.autosave = meta.autosave;
    if (meta?.saved) {
      this.s.savedSource = source;
      this.s.canDiscard = true;
    }
    if (meta?.title) this.s.title = meta.title;
    if (meta?.files) this.s.files = meta.files;
    const first = (this.s.source === '' && !this.s.scene) || documentChanged;
    if (documentChanged) {
      window.clearTimeout(this.s.autosaveTimer);
      if (this.s.saveTimer) window.clearTimeout(this.s.saveTimer);
      this.s.saveTimer = null;
      this.ctx.drafts.cancelPending();
      this.s.positions = {};
      this.s.edges = {};
      this.s.extraLayout = {};
      this.s.needsFit = true;
    }
    if (layout) {
      this.s.extraLayout = layout;
      this.s.edges = structuredClone(layout.edges || {});
      if (layout.tables && (first || Object.keys(this.s.positions).length === 0)) {
        this.s.positions = { ...layout.tables } as Record<string, Pt>;
      }
      if (layout.viewport && first) {
        this.s.zoom = layout.viewport.zoom;
        this.s.pan = { x: layout.viewport.pan_x, y: layout.viewport.pan_y };
        this.s.needsFit = false;
      }
    }
    // preferência local do sidecar: a sessão passa a desenhar o nível de detalhe do documento atual
    const detailChanged = this.syncDetail();
    if (first) {
      this.s.canDiscard = meta?.saved !== false || meta.savedSource !== undefined;
      this.s.savedSource = meta?.savedSource ?? source;
      this.s.hostSource = source;
      this.s.undoStack = [];
      this.s.redoStack = [];
      const session = meta?.session ?? this.ctx.sessions.loadDocSession();
      if (session) {
        if (
          session.pane === 'files' ||
          session.pane === 'schema' ||
          session.pane === CONNECTIONS_PANE_ID ||
          session.pane === 'problems'
        ) {
          this.s.pane = session.pane;
        }
        if (typeof session.editorOpen === 'boolean') {
          this.s.editorOpen = session.editorOpen;
        }
        if (
          typeof session.zoom === 'number' &&
          Number.isFinite(session.zoom) &&
          session.zoom > 0 &&
          session.pan &&
          Number.isFinite(session.pan.x) &&
          Number.isFinite(session.pan.y)
        ) {
          this.s.zoom = session.zoom;
          this.s.pan = { x: session.pan.x, y: session.pan.y };
          this.s.needsFit = false;
        }
        if (Array.isArray(session.selection)) {
          this.s.selection = session.selection.filter((s): s is string => typeof s === 'string');
        }
        if (typeof session.selectedEnum === 'string' || session.selectedEnum === null) {
          this.s.selectedEnum = session.selectedEnum;
        }
      }
      // tela estreita: a câmera salva é de outra largura, abre ajustado à tela (#252)
      if (this.s.narrow) this.s.needsFit = true;
    }
    this.s.hostSource = source;
    if (source === this.s.source && !first) {
      if (detailChanged || this.collapseChanged()) this.computeScene();
      this.ctx.render.renderChrome();
      this.ctx.render.scheduleRender();
      return;
    }
    this.s.source = source;
    this.ctx.editor.syncEditorValue();
    this.freshDocument = first;
    this.reanalyze();
    this.freshDocument = false;
    // outro arquivo: a base do git é a do arquivo novo
    if (documentChanged && this.s.diff.status !== 'off') this.ctx.diffs.startDiff();
    this.ctx.render.renderAll();
    if (!incomingVirtual && !this.s.sampleChecked) {
      this.s.sampleChecked = true;
      const alreadyShown = this.ctx.guide.hasSampleBeenShown();
      if (!alreadyShown) {
        this.ctx.guide.markSampleShown();
        if (meta?.emptyWorkspace && source.trim() === '' && !isPublicDemo() && !this.ctx.collab.isActive()) {
          this.openSample();
          return;
        }
      }
    }
    this.ctx.guide.maybeStartGuide(meta?.guideState);
    if (first && !incomingVirtual) this.ctx.drafts.offerRestore();
  }

  /**
   * Abre o `sample.dbml` em modo virtual (somente memória): nunca envia patches nem sidecar ao host,
   * permitindo visualizar o exemplo mesmo com um projeto aberto e voltar para qualquer arquivo dele.
   */
  openSample(): void {
    if (this.ctx.collab.isActive()) {
      this.ctx.chrome.toast(t('Saia da sala ao vivo para ver o exemplo.'));
      return;
    }
    this.ctx.guide.markSampleShown();
    this.s.sampleChecked = true;
    this.s.patchError = null;
    this.s.virtualSample = true;
    this.setDocument(
      SAMPLE_DBML,
      { tables: {} },
      { saved: true, title: SAMPLE_DOC_NAME, documentId: VIRTUAL_SAMPLE_DOC_ID },
    );
    // o exemplo sempre abre inteiro na tela, mesmo com a câmera de uma visita anterior (#251)
    this.s.needsFit = true;
    this.ctx.render.scheduleRender();
  }

  /** Registra a falha de uma chamada ao Wasm; se for fatal, tenta reinstanciar o módulo ou avisa o usuário (#76). */
  wasmFailed(context: string, e: unknown): boolean {
    console.error(`Error in ${context}:`, e);
    if (!isFatalWasmError(e)) return false;
    this.s.session = null;
    if (!this.s.engineFailed) {
      this.s.engineFailed = true;
      if (this.s.wasm?.reinit && this.s.wasmRecoveryCount < MAX_WASM_RECOVERY_ATTEMPTS && !this.s.wasmRecovering) {
        this.s.wasmRecovering = true;
        this.s.wasmRecoveryCount++;
        this.ctx.chrome.toast(t('O motor de análise falhou; reiniciando…'));
        this.ctx.chrome.renderStatus();
        void this.s.wasm
          .reinit()
          .then((fresh) => {
            if (this.s.destroyed) return;
            this.s.wasm = fresh;
            this.s.engineFailed = false;
            this.s.wasmRecovering = false;
            this.reanalyze();
            this.ctx.render.renderAll();
            this.ctx.chrome.toast(t('Motor de análise recuperado.'));
          })
          .catch((reinitErr) => {
            console.error('Failed to re-instantiate Wasm:', reinitErr);
            this.s.wasmRecovering = false;
            this.ctx.chrome.toast(t('O motor de análise falhou. Exporte o DBML e recarregue a página para continuar.'));
            this.ctx.chrome.renderStatus();
          });
      } else {
        this.ctx.chrome.toast(t('O motor de análise falhou. Exporte o DBML e recarregue a página para continuar.'));
        this.ctx.chrome.renderStatus();
      }
    }
    return true;
  }

  reanalyze(autoExpand = true): void {
    if (!this.s.wasm || this.s.engineFailed) return;
    this.syncDetail();
    const previous = this.s.schema;
    try {
      const r = this.analysisSession()?.analyze(this.s.source) ?? this.s.wasm.parse_and_analyze(this.s.source);
      const hasError = (r.diagnostics as Diagnostic[]).some((d) => d.severity === 'error');
      this.s.diags = r.diagnostics;
      this.s.transport.sendDiagnostics?.(this.s.diags);
      this.s.enums = r.enums || [];
      // mantém o último esquema válido durante a digitação para não piscar o Empty State
      if (hasError && r.schema.tables.length === 0 && this.s.lastValid) {
        this.s.schema = this.s.lastValid;
      } else {
        this.s.schema = r.schema;
        if (!hasError || r.schema.tables.length > 0) this.s.lastValid = r.schema;
      }
    } catch (e) {
      this.wasmFailed('analyzing DBML via Wasm', e);
    }
    if (!this.freshDocument && autoExpand) {
      this.carryRenamedGroup(previous);
      this.expandGrownGroups(previous);
    }
    this.s.selection = this.s.selection.filter((n) => this.s.schema.tables.some((t) => qualifiedTableName(t) === n));
    this.computeScene();
    this.ctx.diffs.syncDiff();
  }

  /** Sessão Wasm (criada sob demanda); `null` se o host não a exporta ou já foi liberada. */
  analysisSession(): WasmSession | null {
    if (this.s.session) return this.s.session;
    if (this.s.destroyed || !this.s.wasm?.Session) return null;
    this.s.session = new this.s.wasm.Session();
    // a sessão nova não conhece o nível de detalhe: reenvia o do documento
    this.s.detailKey = '{}';
    this.pushDetail(this.s.session);
    this.s.collapsedKey = '[]';
    return this.s.session;
  }

  /** Configuração de detalhe do documento (aceita formato canônico e legado). */
  detailLevels(): DetailConfig {
    return parseDetail(this.s.extraLayout.detail);
  }

  /** Grupos recolhidos que valem agora: só os que o esquema tem e que têm alguma tabela. */
  collapsedGroups(): Set<string> {
    const stored = collapsedGroupNames(this.s.extraLayout.groups);
    const live = new Set(this.s.schema.groups.filter((g) => g.tables.length > 0).map((g) => g.name));
    return new Set([...stored].filter((name) => live.has(name)));
  }

  /**
   * Recolhe ou expande um grupo e grava o sidecar (o `.dbml` não muda). Recolher grupo inexistente
   * ou vazio é ignorado. Devolve `true` se o estado mudou.
   */
  setGroupCollapsed(name: string, collapsed: boolean): boolean {
    const current = collapsedGroupNames(this.s.extraLayout.groups).has(name);
    if (current === collapsed) return false;
    if (collapsed && !this.s.schema.groups.some((g) => g.name === name && g.tables.length > 0)) return false;
    this.applyGroupLayout(withGroupCollapsed(this.s.extraLayout.groups, name, collapsed));
    return true;
  }

  /** Leva cor e recolhimento do grupo para o novo nome (mesmo caminho da cor do grupo). */
  renameGroupLayout(from: string, to: string): void {
    const groups = this.s.extraLayout.groups;
    const next = renameGroupEntry(groups, from, to);
    if (next !== groups) {
      this.s.selectedBlocks = this.s.selectedBlocks.map((g) => (g === from ? to : g));
      this.applyGroupLayout(next);
    }
  }

  /** Se exatamente um `TableGroup` mudou de nome no texto, leva a entrada de `groups` junto (D12). */
  private carryRenamedGroup(previous: import('../types').Schema): void {
    if (this.ctx.collab.isViewer()) return;
    const pair = renamedGroupPair(previous, this.s.schema);
    if (pair) this.renameGroupLayout(pair[0], pair[1]);
  }

  /**
   * Tabela criada em ou movida para um grupo recolhido expande o grupo. Fica no mesmo passo de
   * desfazer da edição de texto (a foto de antes já guarda o grupo recolhido).
   */
  private expandGrownGroups(previous: import('../types').Schema): void {
    if (this.s.diff.status !== 'off' || this.ctx.collab.isViewer()) return;
    const grown = grownCollapsedGroups(previous, this.s.schema, collapsedGroupNames(this.s.extraLayout.groups));
    for (const group of grown) this.applyGroupLayout(withGroupCollapsed(this.s.extraLayout.groups, group, false));
  }

  /** Grupos que a cena desenha recolhidos: no modo Comparar tudo aparece expandido (D9). */
  effectiveCollapsed(): string[] {
    if (this.s.diff.status !== 'off') return [];
    return [...this.collapsedGroups()].sort();
  }

  /** Os grupos recolhidos vigentes diferem dos que a sessão conhece. */
  private collapseChanged(): boolean {
    return !!this.s.session?.set_collapsed_groups && JSON.stringify(this.effectiveCollapsed()) !== this.s.collapsedKey;
  }

  /** Envia os grupos recolhidos vigentes à sessão; `true` se mudou (a cena precisa ser recalculada). */
  private syncCollapsed(): boolean {
    const session = this.analysisSession();
    if (!session?.set_collapsed_groups) return false;
    const groups = this.effectiveCollapsed();
    const key = JSON.stringify(groups);
    if (key === this.s.collapsedKey) return false;
    try {
      session.set_collapsed_groups(groups);
    } catch (e) {
      this.wasmFailed('set_collapsed_groups', e);
      return false;
    }
    this.s.collapsedKey = key;
    return true;
  }

  private applyGroupLayout(groups: GroupLayoutMap | undefined): void {
    const { groups: _old, ...rest } = this.s.extraLayout;
    this.s.extraLayout = groups ? { ...rest, groups } : rest;
    this.queueSaveLayout();
  }

  /** Configuração que a sessão desenha: no modo Comparar todas as colunas aparecem. */
  private effectiveDetail(): Record<string, unknown> {
    if (this.s.diff.status !== 'off') return {};
    return (toSidecarDetail(this.detailLevels()) ?? {}) as Record<string, unknown>;
  }

  private pushDetail(session: WasmSession): boolean {
    if (!session.set_detail) return false;
    const levels = this.effectiveDetail();
    const key = JSON.stringify(levels);
    if (key === this.s.detailKey) return false;
    try {
      session.set_detail(levels);
    } catch (e) {
      this.wasmFailed('set_detail', e);
      return false;
    }
    this.s.detailKey = key;
    return true;
  }

  /** Envia o nível de detalhe vigente à sessão; `true` se mudou (a cena precisa ser recalculada). */
  syncDetail(): boolean {
    const session = this.analysisSession();
    return session ? this.pushDetail(session) : false;
  }

  /**
   * Grava a configuração de detalhe no sidecar (vazio remove a chave, as demais ficam) e
   * recalcula a cena com as novas alturas.
   */
  setDetailLevels(config: DetailConfig, recompute = true): void {
    const { detail: _old, ...rest } = this.s.extraLayout;
    const saved = toSidecarDetail(config);
    this.s.extraLayout = saved ? { ...rest, detail: saved } : rest;
    const changed = this.syncDetail();
    if (changed && recompute) this.computeScene();
    this.queueSaveLayout();
  }

  /** Reaplica o nível de detalhe (o modo Comparar mostra tudo) e recalcula a cena se mudou. */
  refreshDetail(): void {
    // também os grupos recolhidos: o modo Comparar e a sala mudam o que vale sem ação local
    const detail = this.syncDetail();
    if (detail || this.collapseChanged()) this.computeScene();
  }

  computeScene(): void {
    if (!this.s.wasm || this.s.engineFailed) return;
    const known: Record<string, Pt> = {};
    for (const t of this.s.schema.tables) {
      const qname = qualifiedTableName(t);
      if (this.s.positions[qname]) known[qname] = this.s.positions[qname];
    }
    if (this.s.pendingNew && !known[this.s.pendingNew]) {
      const c = this.ctx.canvas.viewCenter();
      const desired = this.s.pendingPos ?? { x: Math.round(c.x - CARD_W / 2), y: Math.round(c.y - 60) };
      const placed = this.s.pendingPos ? desired : this.findFreeTableSpot(desired, known);
      known[this.s.pendingNew] = placed;
      this.s.positions[this.s.pendingNew] = placed;
    }
    this.syncCollapsed();
    try {
      this.s.scene = this.analysisSession()?.compute_scene(this.s.source, known) ?? this.s.wasm.compute_scene(this.s.source, known);
      this.s.edgesDirty = false;
      for (const k of Object.keys(this.s.scene!.positions)) {
        if (!this.s.positions[k]) this.s.positions[k] = this.s.scene!.positions[k];
      }
    } catch (e) {
      this.wasmFailed('compute_scene', e);
    }
    this.s.pendingNew = null;
    this.s.pendingPos = null;
    this.ctx.groups.syncSelection();
  }

  /**
   * Espaço livre perto de `desired` para a tabela nova: sem sobrepor cartões ou blocos (#230) nem
   * ficar embaixo da Legenda ou do Minimapa, de preferência dentro da parte visível (#251).
   */
  private findFreeTableSpot(desired: Pt, known: Record<string, Pt>): Pt {
    const newTbl = this.s.schema.tables.find((t) => qualifiedTableName(t) === this.s.pendingNew);
    const newH = cardH(Math.max(1, newTbl?.columns.length ?? 2));
    const rects: Box[] = [];
    for (const t of this.s.schema.tables) {
      const p = known[qualifiedTableName(t)];
      if (p) rects.push({ x: p.x, y: p.y, w: CARD_W, h: cardH(t.columns.length) });
    }
    for (const b of this.s.scene?.blocks ?? []) rects.push({ x: b.x, y: b.y, w: b.w, h: b.h });
    rects.push(...this.ctx.canvas.overlayWorldRects());
    return findFreeSpot(desired, { w: CARD_W, h: newH }, rects, {
      gap: FREE_SPOT.GAP,
      maxRing: FREE_SPOT.MAX_RING,
      visible: this.ctx.canvas.visibleWorldRect() ?? undefined,
    });
  }

  // ───────────────────────── comandos / patches ─────────────────────────

  isDirty(): boolean {
    if (this.s.virtualSample) return false;
    return !this.s.canDiscard || this.s.source !== this.s.savedSource || this.s.source !== this.s.hostSource || this.s.patchError !== null;
  }

  fullReplace(updated: string): TextPatch {
    const old = this.s.source;
    const lines = old.split('\n');
    return {
      range: {
        start: { line: 0, character: 0 },
        end: { line: lines.length - 1, character: lines[lines.length - 1].length },
      },
      byte_start: 0,
      byte_end: new TextEncoder().encode(old).length,
      new_text: updated,
      updated_source: updated,
    };
  }

  applyPatch(patch: TextPatch): void {
    if (!patch.new_text && patch.byte_start === patch.byte_end) return;
    if (this.ctx.collab.blockViewerEdit()) return;
    const previous = this.s.source;
    this.s.source = patch.updated_source ?? this.s.source;
    this.sendPatch(patch, previous);
    this.ctx.editor.syncEditorValue();
    this.reanalyze();
  }

  sendPatch(patch: TextPatch, previous: string): void {
    const updated = patch.updated_source ?? this.s.source;
    const documentId = this.s.documentId;
    if (this.s.virtualSample) {
      this.s.hostSource = updated;
      return;
    }
    if (this.ctx.collab.isActive()) {
      this.ctx.collab.notifyLocalSourceChange(updated);
      // Sala direta: o documento vive neste navegador; `hostSource` segue o que o servidor local tem em disco.
      if (this.ctx.collab.persistsRoomOnClient()) this.ctx.collab.scheduleRoomSave();
      else this.s.hostSource = updated;
      return;
    }
    this.s.patchQueue = this.s.patchQueue.then(async () => {
      if (this.s.patchError) return;
      try {
        await this.s.transport.sendPatch({ ...patch, expected_source: previous, expected_file: documentId });
        this.s.hostSource = updated;
        this.ctx.drafts.onPersisted();
      } catch (error) {
        this.s.patchError = error instanceof Error ? error : new Error(String(error));
        console.error('DBML persistence failed:', error);
        this.notifyPersistenceFailure(this.s.patchError.message);
      }
    });
    this.ctx.drafts.schedule();
    this.scheduleAutosave();
  }

  private scheduleAutosave(): void {
    window.clearTimeout(this.s.autosaveTimer);
    if (!this.s.autosave || !this.s.transport.saveDocument) return;
    this.s.autosaveTimer = window.setTimeout(() => {
      if (this.isDirty()) void this.saveDocument();
    }, 600);
  }

  saveDocument(): Promise<boolean> {
    window.clearTimeout(this.s.autosaveTimer);
    if (this.s.virtualSample) return Promise.resolve(true);
    const source = this.s.source;
    const documentId = this.s.documentId;
    const result = this.s.patchQueue.then(async () => {
      try {
        if (this.s.hostSource !== source) {
          const old = this.s.hostSource;
          const lines = old.split('\n');
          await this.s.transport.sendPatch({
            range: { start: { line: 0, character: 0 }, end: { line: lines.length - 1, character: lines[lines.length - 1].length } },
            byte_start: 0, byte_end: new TextEncoder().encode(old).length,
            new_text: source, expected_source: old, expected_file: documentId,
          });
          this.s.hostSource = source;
        }
        await this.s.transport.saveDocument?.(source, documentId);
        this.s.patchError = null;
        if (this.s.hostSource === source) this.s.savedSource = source;
        this.s.canDiscard = true;
        this.ctx.render.renderChrome();
        return true;
      } catch (error) {
        this.s.patchError = error instanceof Error ? error : new Error(String(error));
        console.error('DBML persistence failed:', error);
        this.notifyPersistenceFailure(this.s.patchError.message);
        return false;
      }
    });
    this.s.patchQueue = result.then(() => undefined);
    return result;
  }

  /** `onError` troca o aviso padrão (a mensagem crua do núcleo) por um texto da ação. */
  dispatch(cmd: Command, options?: { onError?: (error: unknown) => void }): TextPatch | null {
    if (!this.s.wasm || this.s.engineFailed || this.ctx.collab.blockViewerEdit()) return null;
    try {
      const before = this.ctx.history.captureSnapshot();
      const patch: TextPatch = this.s.wasm.apply_command(this.s.source, cmd);
      if (patch.new_text || patch.byte_start !== patch.byte_end) {
        this.ctx.history.pushHistory(before);
      }
      if (patch.renamed_table) {
        const [o, n] = patch.renamed_table;
        if (this.s.positions[o]) {
          this.s.positions[n] = this.s.positions[o];
          delete this.s.positions[o];
        }
        this.s.selection = this.s.selection.map((s) => (s === o ? n : s));
        if (this.s.top === o) this.s.top = n;
        // o nível de detalhe acompanha a tabela renomeada
        const levels = this.detailLevels();
        const renamed = renameDetail(levels, o, n);
        if (renamed !== levels) {
          this.setDetailLevels(renamed, false);
        }
      }
      if (patch.created_tables?.length) this.placeCreatedTables(patch.created_tables);
      if (patch.created_table) {
        this.s.pendingNew = patch.created_table;
        this.s.selection = [patch.created_table];
        this.s.selectedEnum = null;
        this.s.prefs.inspector = true;
        this.s.focusCol = null;
      }
      if (patch.renamed_enum) {
        const [o, n] = patch.renamed_enum;
        const ok = `enum:${o}`, nk = `enum:${n}`;
        if (this.s.positions[ok]) {
          this.s.positions[nk] = this.s.positions[ok];
          delete this.s.positions[ok];
        }
        if (this.s.selectedEnum === o) this.s.selectedEnum = n;
      }
      if (patch.created_enum) {
        this.s.selectedEnum = patch.created_enum;
        this.s.selection = [];
        this.s.selectedRef = null;
        this.s.prefs.inspector = true;
      }
      if (patch.created_column) {
        this.s.selection = [patch.created_column[0]];
        this.s.openColTable = patch.created_column[0];
        this.s.openCol = patch.created_column[1];
        this.s.focusCol = patch.created_column;
        this.s.prefs.inspector = true;
      }
      this.applyPatch(patch);
      if (patch.created_tables?.length) this.publishCreatedTables(patch.created_tables);
      if (patch.should_relayout) this.relayout(false, false);
      this.ctx.render.scheduleRender();
      return patch;
    } catch (e) {
      if (!this.wasmFailed('apply_command', e)) (options?.onError ?? ((error) => this.ctx.chrome.toast(errorMessage(error))))(e);
      return null;
    }
  }

  /**
   * Posiciona as tabelas coladas/duplicadas antes da análise: com origem no documento, em
   * `origem + copy_offset` (x e y; uma cascata ao repetir); sem origem, no centro da vista em
   * degraus. A seleção passa a ser as tabelas novas.
   */
  private placeCreatedTables(created: [string, string][]): void {
    const wasm = this.s.wasm;
    if (!wasm) return;
    const sources = created.flatMap(([origin]) => (this.s.positions[origin] ? [{ ...this.s.positions[origin] }] : []));
    const offset = sources.length ? wasm.copy_offset(sources, Object.values(this.s.positions)) : 0;
    const center = this.ctx.canvas.viewCenter();
    let step = 0;
    for (const [origin, name] of created) {
      const from = this.s.positions[origin];
      if (from) {
        this.s.positions[name] = { x: from.x + offset, y: from.y + offset };
        continue;
      }
      this.s.positions[name] = {
        x: Math.round(center.x - CARD_W / 2) + step * CANVAS_EDIT.PASTE_CASCADE_STEP,
        y: Math.round(center.y - CANVAS_EDIT.PASTE_ANCHOR_Y) + step * CANVAS_EDIT.PASTE_CASCADE_STEP,
      };
      step++;
    }
    this.s.selection = created.map(([, name]) => name);
    this.s.selectedEnum = null;
    this.s.selectedRef = null;
    this.s.top = created[created.length - 1][1];
    this.s.prefs.inspector = true;
    this.s.focusCol = null;
  }

  /** Posições das tabelas novas vão ao sidecar e à sala (o texto já foi publicado pelo patch). */
  private publishCreatedTables(created: [string, string][]): void {
    for (const [, name] of created) {
      const p = this.s.positions[name];
      if (p) this.ctx.collab.notifyLocalTablePos(name, p.x, p.y);
    }
    this.queueSaveLayout();
  }

  relayout(fit = true, recordHistory = true): void {
    if (!this.s.wasm || this.s.engineFailed) return;
    try {
      if (recordHistory) this.ctx.history.pushHistory();
      // grupos recolhidos entram como blocos (D7); as posições atuais guiam o arranjo interno
      const session = this.analysisSession();
      this.syncCollapsed();
      const r = session?.auto_layout?.(this.s.source, this.s.positions) ?? this.s.wasm.compute_layout(this.s.source, {});
      this.ctx.render.glide(() => {
        this.s.positions = { ...r.positions };
        this.computeScene();
        if (fit) this.ctx.canvas.fit();
      });
      this.queueSaveLayout();
    } catch (e) {
      this.wasmFailed('auto-layout', e);
    }
  }

  /** Na demo o aviso de conexão da barra de status já explica; o "tente salvar novamente" só confundiria. */
  private notifyPersistenceFailure(message: string): void {
    if (isPublicDemo()) return;
    this.ctx.chrome.toast(this.persistenceHint(message));
  }

  private persistenceHint(message: string): string {
    return /^(Disconnected;|Connection lost;|Active file changed;|Document changed outside this editor;)/.test(message)
      ? diagnosticMessage(message)
      : t('Suas alterações continuam abertas. Tente salvar novamente ou exporte uma cópia em DBML.');
  }

  layoutFailed(error: unknown, dbmlSaved = false): void {
    if (this.s.destroyed) return;
    console.error('Diagram layout save failed:', error);
    this.ctx.chrome.toast(t(dbmlSaved
      ? 'O DBML foi salvo, mas o layout do diagrama não foi gravado. Tente salvar novamente.'
      : 'O layout do diagrama não foi gravado. Tente salvar novamente.'));
  }

  async openProjectFile(path: string): Promise<void> {
    try {
      await this.s.transport.openFile?.(path);
    } catch (error) {
      console.error('Project file open failed:', error);
      const message = error instanceof Error ? error.message : String(error);
      this.ctx.chrome.toast(/not found|no such file|enoent/i.test(message)
        ? t('O arquivo foi movido ou removido. Escolha o arquivo novamente.')
        : /permission|access denied|eacces/i.test(message)
          ? t('Sem acesso ao arquivo. Verifique as permissões ou abra uma cópia.')
          : t('Não foi possível abrir o arquivo. Selecione-o novamente.'));
    }
  }

  /** Layout atual do diagrama no formato do sidecar (posições, arestas, viewport e o restante de `extraLayout`). */
  currentLayout(): SidecarLayout {
    return {
      ...(this.s.extraLayout as SidecarLayout),
      tables: { ...this.s.positions },
      edges: Object.fromEntries(Object.entries(this.s.edges).sort(([a], [b]) => a.localeCompare(b))),
      viewport: { zoom: this.s.zoom, pan_x: this.s.pan.x, pan_y: this.s.pan.y },
    };
  }

  /** Adota um layout de sidecar vindo de fora (rascunho local); a cena é recalculada pela próxima análise. */
  applyLayout(layout: SidecarLayout): void {
    this.s.extraLayout = layout;
    this.s.edges = structuredClone(layout.edges || {});
    if (layout.tables) this.s.positions = { ...layout.tables } as Record<string, Pt>;
    if (layout.viewport) {
      this.s.zoom = layout.viewport.zoom;
      this.s.pan = { x: layout.viewport.pan_x, y: layout.viewport.pan_y };
      this.s.needsFit = false;
    }
  }

  async saveLayout(): Promise<void> {
    if (this.s.destroyed || this.s.virtualSample) return;
    if (this.s.saveTimer) window.clearTimeout(this.s.saveTimer);
    this.s.saveTimer = null;
    const layout = this.currentLayout();
    this.ctx.collab.notifyLocalLayoutStyle(layout);
    await this.s.transport.saveLayout(layout, this.s.documentId);
  }

  queueSaveLayout(): void {
    if (this.s.destroyed || this.s.virtualSample) return;
    this.ctx.drafts.schedule({ layoutOnly: true });
    if (this.s.saveTimer) window.clearTimeout(this.s.saveTimer);
    this.s.saveTimer = window.setTimeout(() => {
      if (this.s.destroyed) return;
      void this.saveLayout().catch((error) => this.layoutFailed(error));
    }, 300);
  }

  // ───────────────────────── ações ─────────────────────────

  /** Aplica um preset de colunas à tabela selecionada (um passo de undo; sem tabela ou sem novidade avisa). */
  applyColumnPreset(id: ActionId): void {
    const entry = COLUMN_PRESET_ACTIONS.find((p) => p.action === id);
    const table = this.s.selection.length === 1 ? this.s.selection[0] : null;
    if (!entry || !table) {
      this.ctx.chrome.toast(translate("Selecione uma tabela para adicionar a predefinição de coluna"));
      return;
    }
    const patch = this.dispatch({ action: 'add_column_preset', payload: { table, preset: entry.preset } });
    if (patch && !patch.new_text && patch.byte_start === patch.byte_end) {
      this.ctx.chrome.toast(translate('{}: as colunas já existem', entry.label));
    }
  }
}

export class HistoryStack extends WorkbenchPart {
  clonePositions(pos: Record<string, Pt> = this.s.positions): Record<string, Pt> {
    const out: Record<string, Pt> = {};
    for (const k of Object.keys(pos)) {
      out[k] = { x: pos[k].x, y: pos[k].y };
    }
    return out;
  }

  positionsEqual(a: Record<string, Pt>, b: Record<string, Pt>): boolean {
    const ka = Object.keys(a);
    const kb = Object.keys(b);
    if (ka.length !== kb.length) return false;
    for (const k of ka) {
      const pa = a[k];
      const pb = b[k];
      if (!pb || pa.x !== pb.x || pa.y !== pb.y) return false;
    }
    return true;
  }

  captureSnapshot(): Snapshot {
    return {
      source: this.s.source,
      positions: this.clonePositions(),
      selection: [...this.s.selection],
      selectedEnum: this.s.selectedEnum,
      selectedRef: this.s.selectedRef ? { ...this.s.selectedRef } : null,
      edges: structuredClone(this.s.edges),
      detail: parseDetail(this.s.extraLayout.detail),
      collapsed: [...collapsedGroupNames(this.s.extraLayout.groups)].sort(),
      selectedBlocks: [...(this.s.selectedBlocks ?? [])],
    };
  }

  pushHistory(snap = this.captureSnapshot()): void {
    const last = this.s.undoStack[this.s.undoStack.length - 1];
    if (
      last &&
      last.source === snap.source &&
      this.positionsEqual(last.positions, snap.positions) &&
      JSON.stringify(last.edges) === JSON.stringify(snap.edges) &&
      JSON.stringify(last.detail) === JSON.stringify(snap.detail) &&
      JSON.stringify(last.collapsed) === JSON.stringify(snap.collapsed)
    ) {
      return;
    }
    if (this.s.undoStack.length >= 100) this.s.undoStack.shift();
    this.s.undoStack.push(snap);
    this.s.redoStack = [];
  }

  /**
   * Restaura um snapshot do histórico. Em sala ao vivo o texto NUNCA é restaurado: o snapshot guarda o
   * documento inteiro e reaplicá-lo apagaria as edições dos peers (decisão: desfazer de texto fica
   * desabilitado na sala, com aviso; posições, arestas e seleção continuam desfazíveis e as posições
   * restauradas são publicadas na sala).
   */
  private restoreSnapshot(snap: Snapshot): void {
    const inRoom = this.ctx.collab.isActive();
    const sourceChanged = !inRoom && snap.source !== this.s.source;
    const currentDetail = parseDetail(this.s.extraLayout.detail);
    const detailChanged = JSON.stringify(currentDetail) !== JSON.stringify(snap.detail);
    const edgesChanged = JSON.stringify(this.s.edges) !== JSON.stringify(snap.edges);
    const currentCollapsed = collapsedGroupNames(this.s.extraLayout.groups);
    const wantCollapsed = new Set(snap.collapsed ?? []);
    const collapsedScope = inRoom ? (snap.collapsedChanged ?? []) : null;
    const collapsedKeys = collapsedScope ?? [...new Set([...currentCollapsed, ...wantCollapsed])];
    const collapsedChanged = !!snap.collapsed &&
      collapsedKeys.some((g) => currentCollapsed.has(g) !== wantCollapsed.has(g));
    if (
      inRoom &&
      !collapsedChanged &&
      snap.source !== this.s.source &&
      this.positionsEqual(snap.positions, this.s.positions) &&
      !detailChanged &&
      !edgesChanged
    ) {
      this.ctx.collab.warnTextUndoInRoom();
    }
    const from = this.clonePositions();
    this.s.positions = this.clonePositions(snap.positions);
    this.s.edges = structuredClone(snap.edges);
    const { detail: _current, ...layout } = this.s.extraLayout;
    const restoredDetail = toSidecarDetail(snap.detail);
    this.s.extraLayout = restoredDetail ? { ...layout, detail: restoredDetail } : layout;
    if (snap.collapsed) this.restoreCollapsed(snap.collapsed, collapsedScope);
    this.s.selection = [...snap.selection];
    this.s.selectedBlocks = [...(snap.selectedBlocks ?? [])];
    this.s.selectedEnum = snap.selectedEnum;
    this.s.selectedRef = snap.selectedRef ? { ...snap.selectedRef } : null;
    if (sourceChanged) {
      const previous = this.s.source;
      const patch = this.ctx.doc.fullReplace(snap.source);
      this.s.source = snap.source;
      this.ctx.doc.sendPatch(patch, previous);
      this.ctx.editor.syncEditorValue();
    }
    this.ctx.doc.reanalyze(false);
    this.ctx.doc.queueSaveLayout();
    if (inRoom) {
      for (const [name, pos] of Object.entries(this.s.positions)) {
        const before = from[name];
        if (!before || before.x !== pos.x || before.y !== pos.y) this.ctx.collab.notifyLocalTablePos(name, pos.x, pos.y);
      }
    }
    // desfazer/refazer um movimento: os cartões deslizam de volta
    const to = this.s.positions;
    this.s.positions = from;
    this.ctx.render.glide(() => { this.s.positions = to; });
  }

  /** Volta os grupos recolhidos da foto (cor e demais campos do grupo ficam); com `scope`, só mexe nesses grupos. */
  private restoreCollapsed(names: string[], scope: readonly string[] | null = null): void {
    const want = new Set(names);
    let groups = this.s.extraLayout.groups;
    const current = collapsedGroupNames(groups);
    const keys = scope ?? [...new Set([...current, ...want])];
    for (const group of keys) {
      if (current.has(group) !== want.has(group)) groups = withGroupCollapsed(groups, group, want.has(group));
    }
    const { groups: _old, ...rest } = this.s.extraLayout;
    this.s.extraLayout = groups ? { ...rest, groups } : rest;
  }

  undo(): void {
    if (this.ctx.collab.blockViewerEdit()) return;
    const prev = this.s.undoStack.pop();
    if (!prev) return;
    if (this.s.redoStack.length >= 100) this.s.redoStack.shift();
    const redoSnap = this.captureSnapshot();
    if (prev.collapsedChanged) redoSnap.collapsedChanged = [...prev.collapsedChanged];
    this.s.redoStack.push(redoSnap);
    this.restoreSnapshot(prev);
  }

  redo(): void {
    if (this.ctx.collab.blockViewerEdit()) return;
    const next = this.s.redoStack.pop();
    if (!next) return;
    if (this.s.undoStack.length >= 100) this.s.undoStack.shift();
    const undoSnap = this.captureSnapshot();
    if (next.collapsedChanged) undoSnap.collapsedChanged = [...next.collapsedChanged];
    this.s.undoStack.push(undoSnap);
    this.restoreSnapshot(next);
  }
}
