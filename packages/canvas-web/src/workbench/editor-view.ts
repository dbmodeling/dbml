/**
 * Editor DBML: textarea com realce sincronizado, rolagem, diagnósticos inline e mover linhas.
 */

import { Diagnostic, TextPatch, qualifiedTableName } from '../types';
import { diagnosticMessage, t, t as translate } from '../i18n';
import { tokenizeLine, tableLineRange } from '../dbml-highlight';
import { esc, ICON } from './shared';
import { WorkbenchPart } from './part';

export class EditorView extends WorkbenchPart {
  /** Um painel esquerdo por vez: abrir o editor recolhe a barra lateral. */
  openEditor(): void {
    this.s.editorOpen = true;
    this.s.prefs.sidebar = false;
  }

  renderEditor(): void {
    if (this.ctx.render.leftPane() !== 'dbml') return;
    const errs = this.ctx.chrome.errorCount();
    const lines = this.s.source.split('\n');
    let hl: [number, number] | null = null;
    if (this.s.selection.length === 1) {
      const t = this.s.schema.tables.find((x) => qualifiedTableName(x) === this.s.selection[0]);
      if (t) hl = tableLineRange(lines, t.schema, t.name);
    }
    const crumb =
      this.s.selection.length === 1 && hl
        ? `<span style="display:flex">${ICON('ChevronRight', 12)}</span><span style="color:var(--text)">${t('Tabela')} ${esc(this.s.selection[0])}</span>`
        : '';
    const state = errs ? t(errs === 1 ? '{} erro' : '{} erros', errs)
      : this.ctx.doc.isDirty() ? t('Alterações não salvas') : t('sincronizado');
    this.s.els['ed-head'].innerHTML = `<span style="color:var(--accent);display:flex">${ICON('FileCode', 14)}</span><span>${esc(this.s.title)}</span>${crumb}<span class="grow"></span>
      <span class="state" style="color:${errs ? 'var(--danger)' : this.ctx.doc.isDirty() ? 'var(--muted)' : 'var(--ok)'}">${ICON(errs ? 'CircleX' : 'RefreshCw', 12)}${state}</span>
      <button class="ib" data-act="FormatDocument" title="${translate("Formatar documento · Alt+Shift+F")}">${ICON('WandSparkles', 14)}</button>
      <button class="ib" data-act="ToggleEditor" title="${translate("Fechar editor · Ctrl+E")}">${ICON('X', 14)}</button>`;
    const key = [this.s.prefs.lang, this.s.source, this.s.selection.join('\u0001'), this.s.diags.map((d) => `${d.severity}${d.range.start.line}:${d.range.start.character}:${d.range.end.character}${d.message}`).join('\u0002')].join('\u0000');
    if (key === this.s.edKey) return;
    this.s.edKey = key;
    const tokHtml = (text: string) =>
      tokenizeLine(text).map((t) => `<span class="t-${t.kind}">${esc(t.text)}</span>`).join('');
    const errAt = new Map<number, Diagnostic>();
    for (const d of this.s.diags) if (d.severity === 'error' && !errAt.has(d.range.start.line)) errAt.set(d.range.start.line, d);
    this.s.els['ebd-in'].innerHTML = lines
      .map((line, i) => {
        const d = errAt.get(i);
        let code: string;
        if (d) {
          const s = Math.min(d.range.start.character, line.length);
          let e = d.range.end.line === i ? Math.min(d.range.end.character, line.length) : line.length;
          if (e <= s) e = s + (/^\w+/.exec(line.slice(s))?.[0].length || 1);
          code = `${tokHtml(line.slice(0, s))}<span class="wavy">${esc(line.slice(s, e))}</span>${tokHtml(line.slice(e))}`;
        } else {
          code = tokHtml(line);
        }
        const on = hl && i >= hl[0] && i <= hl[1];
        return `<div class="ln${on ? ' hl' : ''}${d ? ' err' : ''}"><span class="gut"><span class="num">${i + 1}</span><span class="mark">${d ? '<i></i>' : ''}</span></span><span class="code">${code}</span>${d ? `<span class="emsg">${esc(diagnosticMessage(d.message))}</span>` : ''}</div>`;
      })
      .join('');
    this.syncEditorScroll();
  }

  syncEditorScroll(): void {
    const ta = this.s.els['code'] as HTMLTextAreaElement;
    this.s.els['ebd'].scrollTop = ta.scrollTop;
    this.s.els['ebd'].scrollLeft = ta.scrollLeft;
  }

  // ───────────────────────── editor DBML ─────────────────────────

  syncEditorValue(): void {
    const ta = this.s.els['code'] as HTMLTextAreaElement;
    if (ta.value !== this.s.source) {
      const s = ta.selectionStart, e = ta.selectionEnd, top = ta.scrollTop;
      ta.value = this.s.source;
      ta.setSelectionRange(Math.min(s, this.s.source.length), Math.min(e, this.s.source.length));
      ta.scrollTop = top;
    }
  }

  offsetOf(line: number, ch: number): number {
    const lines = this.s.source.split('\n');
    let off = 0;
    for (let i = 0; i < line && i < lines.length; i++) off += lines[i].length + 1;
    return off + ch;
  }

  moveLine(up: boolean): void {
    if (this.ctx.collab.blockViewerEdit()) return;
    const ta = this.s.els['code'] as HTMLTextAreaElement;
    const line = ta.value.slice(0, ta.selectionStart).split('\n').length - 1;
    try {
      const patch: TextPatch = this.s.wasm!.swap_dbml_lines(this.s.source, line, up);
      if (patch.updated_source && patch.updated_source !== this.s.source) {
        this.ctx.history.pushHistory();
        this.ctx.doc.applyPatch(patch);
        ta.value = this.s.source;
        const nl = up ? line - 1 : line + 1;
        const p = this.offsetOf(nl, 0);
        ta.setSelectionRange(p, p);
        this.ctx.render.scheduleRender();
      }
    } catch (e) {
      console.error(e);
    }
  }
}
