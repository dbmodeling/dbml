/**
 * Edição básica de tabelas no canvas: copiar/recortar/colar/duplicar, selecionar tudo, mover com
 * setas, alinhar/distribuir, nível de detalhe do cartão e "ver no DBML". O núcleo (Wasm) faz o
 * trabalho; aqui só há seleção, posições, desfazer e avisos.
 */

import { copyText } from '../clipboard';
import { CANVAS_EDIT } from '../constants';
import {
  cardHeightOf,
  clearTableDetail as clearTableDetailConfig,
  cycleDetailFor,
  withDetail,
  withDetailDefault,
} from '../card-detail';
import { CARD_W } from '../glass';
import { t } from '../i18n';
import { tableLineRange } from '../dbml-highlight';
import { qualifiedTableName, type ArrangeHow, type CardDetail } from '../types';
import { isTextEntry } from './shared';
import { WorkbenchPart } from './part';

/** Rótulo do aviso do nível de detalhe novo. */
const DETAIL_ANNOUNCE: Record<CardDetail, string> = {
  full: 'Detalhe do cartão: todas as colunas',
  keys_only: 'Detalhe do cartão: só chaves',
  collapsed: 'Detalhe do cartão: só cabeçalho',
};

export class TableEditController extends WorkbenchPart {
  // ───────────────────────── seleção ─────────────────────────

  /** Ctrl+A: todas as tabelas (vale também para quem só visualiza a sala). */
  selectAll(): void {
    if (this.s.diff.status !== 'off') return;
    // só o que está visível: tabelas escondidas dão lugar aos blocos
    this.s.selection = this.s.schema.tables.map(qualifiedTableName).filter((n) => !this.ctx.groups.hiddenGroup(n));
    this.s.selectedBlocks = (this.s.scene?.blocks ?? []).map((b) => b.group);
    this.s.selectedEnum = null;
    this.s.selectedRef = null;
    this.ctx.render.scheduleRender();
  }

  // ───────────────────────── área de transferência ─────────────────────────

  /** Há um diálogo ou a paleta aberta: os atalhos do canvas não valem. */
  modalOpen(): boolean {
    const s = this.s;
    return s.paletteOpen || s.quickSearchOpen || s.shortcutsOpen || s.whatsNewOpen || !!s.wb.querySelector('[data-modal]:not(.out)');
  }

  /** Texto selecionado na página fora do canvas (copiar texto tem de continuar funcionando). */
  private pageTextSelected(): boolean {
    const selection = document.getSelection?.();
    if (!selection || selection.isCollapsed || selection.rangeCount === 0) return false;
    return !this.s.els['surface'].contains(selection.anchorNode);
  }

  /** `true` quando o navegador deve tratar o evento: campo de texto, editor DBML, diálogo ou texto selecionado. */
  yieldsToBrowser(checkPageSelection: boolean): boolean {
    return isTextEntry(document.activeElement) || this.modalOpen() || (checkPageSelection && this.pageTextSelected());
  }

  private dbmlOfSelection(names: string[]): string | undefined {
    const wasm = this.s.wasm;
    if (!wasm || this.s.engineFailed || !names.length) return undefined;
    try {
      return wasm.copy_tables(this.s.source, names);
    } catch (e) {
      this.ctx.doc.wasmFailed('copy_tables', e);
      return undefined;
    }
  }

  /** Eventos DOM `copy`/`cut`/`paste` (atalhos): funcionam sem permissão e fora de contexto seguro. */
  onClipboardEvent(e: ClipboardEvent): void {
    const paste = e.type === CANVAS_EDIT.EVENT_PASTE;
    if (this.yieldsToBrowser(!paste)) return;
    if (paste) {
      const text = e.clipboardData?.getData(CANVAS_EDIT.CLIPBOARD_TEXT);
      if (text === undefined) return;
      e.preventDefault();
      this.pasteText(text);
      return;
    }
    const names = [...this.s.selection];
    if (!names.length) return;
    const cut = e.type === CANVAS_EDIT.EVENT_CUT;
    if (cut && this.ctx.collab.blockViewerEdit()) {
      e.preventDefault();
      return;
    }
    const dbml = this.dbmlOfSelection(names);
    if (dbml === undefined || !e.clipboardData) return;
    e.clipboardData.setData(CANVAS_EDIT.CLIPBOARD_TEXT, dbml);
    e.preventDefault();
    if (cut) this.deleteTables(names);
  }

  /** Copiar pela paleta/menu: `navigator.clipboard` (com aviso claro se for negado). */
  async copyToClipboard(): Promise<boolean> {
    const names = [...this.s.selection];
    if (!names.length) {
      this.ctx.chrome.toast(t('Selecione uma ou mais tabelas'));
      return false;
    }
    const dbml = this.dbmlOfSelection(names);
    if (dbml === undefined || !(await copyText(dbml))) {
      this.ctx.chrome.toast(t('Não foi possível copiar para a área de transferência'));
      return false;
    }
    this.ctx.chrome.toast(names.length === 1 ? t('1 tabela copiada') : t('{} tabelas copiadas', names.length));
    return true;
  }

  /** Recortar pela paleta/menu: só exclui se a cópia deu certo. */
  async cutToClipboard(): Promise<void> {
    if (this.ctx.collab.blockViewerEdit()) return;
    const names = [...this.s.selection];
    if (await this.copyToClipboard()) this.deleteTables(names);
  }

  /** Colar pela paleta/menu: lê a área de transferência; se negado, orienta a usar Ctrl+V. */
  async pasteFromClipboard(): Promise<void> {
    if (this.ctx.collab.blockViewerEdit()) return;
    let text: string;
    try {
      text = await navigator.clipboard.readText();
    } catch {
      this.ctx.chrome.toast(t('Não foi possível ler a área de transferência. Use Ctrl+V.'));
      return;
    }
    this.pasteText(text);
  }

  /** Cola o DBML: sem tabela no texto, avisa e nada muda. */
  pasteText(text: string): void {
    this.ctx.doc.dispatch(
      { action: 'paste_tables', payload: { dbml: text } },
      { onError: () => this.ctx.chrome.toast(t('Não há tabelas DBML na área de transferência')) },
    );
  }

  private deleteTables(names: string[]): void {
    if (!names.length) return;
    this.ctx.doc.dispatch({ action: 'delete_tables', payload: { names } });
    this.s.selection = [];
  }

  /** Ctrl+D: duplica todas as tabelas selecionadas num único passo de desfazer. */
  duplicate(): void {
    const names = [...this.s.selection];
    if (!names.length) {
      this.ctx.chrome.toast(t('Selecione uma ou mais tabelas'));
      return;
    }
    this.ctx.doc.dispatch({ action: 'duplicate_tables', payload: { names } });
  }

  // ───────────────────────── mover e alinhar ─────────────────────────

  /** Setas no canvas: move as tabelas selecionadas (8 unidades; com Shift, 1). */
  moveSelection(dx: number, dy: number): void {
    this.ctx.canvas.moveCards([...this.s.selection], dx, dy, [...this.s.selectedBlocks]);
  }

  /** Alinha ou distribui as tabelas selecionadas (2+; distribuir, 3+) com um passo de desfazer. */
  arrange(how: ArrangeHow): void {
    if (this.ctx.collab.blockViewerEdit() || !this.s.wasm || this.s.engineFailed) return;
    const need = how.startsWith('distribute') ? CANVAS_EDIT.DISTRIBUTE_MIN : CANVAS_EDIT.ARRANGE_MIN;
    const names = this.s.selection.filter((n) => this.s.positions[n]);
    if (names.length < need) {
      this.ctx.chrome.toast(t('Selecione ao menos {} tabelas', need));
      return;
    }
    const cards = names.map((name) => {
      const p = this.s.positions[name];
      const table = this.s.schema.tables.find((x) => qualifiedTableName(x) === name);
      const visual = this.ctx.canvas.visualOf(name);
      return { x: p.x, y: p.y, w: visual?.w ?? CARD_W, h: table ? cardHeightOf(table, visual) : (visual?.h ?? 0) };
    });
    let placed: { x: number; y: number }[];
    try {
      placed = this.s.wasm.arrange_cards(cards, how);
    } catch (e) {
      this.ctx.doc.wasmFailed('arrange_cards', e);
      return;
    }
    const moves = names.flatMap((name, i) => {
      const to = placed[i];
      const from = this.s.positions[name];
      return to && (to.x !== from.x || to.y !== from.y) ? [{ name, to }] : [];
    });
    if (!moves.length) return;
    this.ctx.history.pushHistory();
    for (const { name, to } of moves) {
      this.s.positions[name] = { x: to.x, y: to.y };
      this.ctx.collab.notifyLocalTablePos(name, to.x, to.y);
    }
    this.ctx.canvas.recomputeEdges();
    this.ctx.doc.queueSaveLayout();
    this.ctx.render.scheduleRender();
  }

  // ───────────────────────── detalhe do cartão ─────────────────────────

  /**
   * Alterna o detalhe do cartão (todas as colunas, só chaves, só cabeçalho).
   * Com `all = true`, alterna o padrão do diagrama; com `all = false`, alterna a seleção
   * (seleção mista normaliza primeiro para `full`).
   */
  cycleDetail(all: boolean): void {
    if (this.ctx.collab.blockViewerEdit()) return;
    if (this.s.diff.status !== 'off') {
      this.ctx.chrome.toast(t('Saia da comparação para alterar o detalhe dos cartões'));
      return;
    }
    if (all && this.s.schema.tables.length === 0) {
      this.ctx.chrome.toast(t('Selecione uma ou mais tabelas'));
      return;
    }
    const targets = all ? [] : [...this.s.selection];
    if (!all && !targets.length) {
      this.ctx.chrome.toast(t('Selecione uma ou mais tabelas'));
      return;
    }
    const current = this.ctx.doc.detailLevels();
    const { config, target } = cycleDetailFor(current, targets);
    this.ctx.history.pushHistory();
    this.ctx.doc.setDetailLevels(config);
    this.ctx.render.announce(t(DETAIL_ANNOUNCE[target]));
    this.ctx.render.scheduleRender();
  }

  /** Define diretamente o nível padrão do diagrama. */
  setDiagramDetail(level: CardDetail): void {
    if (this.ctx.collab.blockViewerEdit()) return;
    if (this.s.diff.status !== 'off') {
      this.ctx.chrome.toast(t('Saia da comparação para alterar o detalhe dos cartões'));
      return;
    }
    const current = this.ctx.doc.detailLevels();
    const next = withDetailDefault(current, level);
    if (JSON.stringify(current) === JSON.stringify(next)) return;
    this.ctx.history.pushHistory();
    this.ctx.doc.setDetailLevels(next);
    this.ctx.render.announce(t(DETAIL_ANNOUNCE[level]));
    this.ctx.render.scheduleRender();
  }

  /** Define diretamente o nível de detalhe de uma tabela específica. */
  setTableDetail(table: string, level: CardDetail): void {
    if (this.ctx.collab.blockViewerEdit()) return;
    if (this.s.diff.status !== 'off') {
      this.ctx.chrome.toast(t('Saia da comparação para alterar o detalhe dos cartões'));
      return;
    }
    const current = this.ctx.doc.detailLevels();
    const next = withDetail(current, table, level);
    if (JSON.stringify(current) === JSON.stringify(next)) return;
    this.ctx.history.pushHistory();
    this.ctx.doc.setDetailLevels(next);
    this.ctx.render.announce(t(DETAIL_ANNOUNCE[level]));
    this.ctx.render.scheduleRender();
  }

  /** Remove o override de detalhe de uma tabela, voltando ao padrão do diagrama. */
  clearTableDetail(table: string): void {
    if (this.ctx.collab.blockViewerEdit()) return;
    if (this.s.diff.status !== 'off') {
      this.ctx.chrome.toast(t('Saia da comparação para alterar o detalhe dos cartões'));
      return;
    }
    const current = this.ctx.doc.detailLevels();
    const next = clearTableDetailConfig(current, table);
    if (JSON.stringify(current) === JSON.stringify(next)) return;
    this.ctx.history.pushHistory();
    this.ctx.doc.setDetailLevels(next);
    this.ctx.render.announce(t(DETAIL_ANNOUNCE[next.default]));
    this.ctx.render.scheduleRender();
  }

  // ───────────────────────── ver no DBML ─────────────────────────

  /** Abre o editor DBML na tabela selecionada. */
  revealInDbml(): void {
    const name = this.s.selection[0];
    const table = name ? this.s.schema.tables.find((x) => qualifiedTableName(x) === name) : undefined;
    if (!table) {
      this.ctx.chrome.toast(t('Selecione uma ou mais tabelas'));
      return;
    }
    const range = tableLineRange(this.s.source.split('\n'), table.schema, table.name);
    this.ctx.editor.openEditor();
    this.ctx.render.renderChrome();
    const ta = this.s.els['code'] as HTMLTextAreaElement;
    if (range) {
      const offset = this.ctx.editor.offsetOf(range[0], 0);
      ta.setSelectionRange(offset, offset);
      ta.scrollTop = Math.max(0, (range[0] - CANVAS_EDIT.REVEAL_CONTEXT_LINES) * CANVAS_EDIT.EDITOR_LINE_H);
    }
    ta.focus();
  }
}
