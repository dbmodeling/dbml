/**
 * Diálogo "Importar SQL DDL": `ImportSqlDialog` abre o diálogo e cada abertura vira uma
 * `ImportSqlSession`, dona do model, dos elementos e do debounce da prévia.
 */

import { t, t as translate } from '../i18n';
import { IMPORT_DIALECTS, ImportDialect, ImportSqlModel, ImportSqlResult } from '../import-sql';
import type { WorkbenchContext } from './context';
import { esc, ICON } from './shared';
import { WorkbenchPart } from './part';

/** Espera após a última tecla antes de reconverter o SQL na prévia. */
const PREVIEW_DEBOUNCE_MS = 200;

function dialogHtml(model: ImportSqlModel): string {
  return `
      <div role="dialog" aria-modal="true" aria-labelledby="imp-title" style="display:flex;flex-direction:column;min-height:0;overflow:auto">
        <div class="mhd"><div><div class="tt" id="imp-title">${translate("Importar SQL DDL")}</div><div class="st">${translate("Cole instruções CREATE TABLE. A prévia do DBML atualiza enquanto você digita.")}</div></div><span class="grow"></span>
          <button class="ib" id="imp-x" type="button" title="${t("Fechar")}">${ICON('X', 15)}</button></div>
        <div class="mrowh" style="padding:14px 18px">
          <div class="seg row acc" id="imp-dialect">
            ${IMPORT_DIALECTS.map((d) => `<button type="button" data-dialect="${d.value}" class="${model.dialect === d.value ? 'on' : ''}">${d.label}</button>`).join('')}
          </div><span class="grow"></span>
          <input id="imp-file" type="file" accept=".sql,.ddl,text/plain" style="display:none">
          <button class="btn sm" id="imp-pick" type="button">${ICON('FileUp', 13)}${translate("Escolher arquivo .sql…")}</button>
        </div>
        <div class="panes">
          <div class="pane"><div class="ph">${ICON('FileCode', 12)}SQL<span class="grow"></span>${translate("cole ou solte um arquivo .sql")}</div>
            <textarea id="imp-sql" aria-label="SQL DDL" spellcheck="false" placeholder="CREATE TABLE users (id serial PRIMARY KEY, ...);"></textarea></div>
          <div class="pane"><div class="ph">${ICON('Eye', 12)}${translate("Prévia do DBML")}<span class="grow"></span>${translate("somente leitura")}</div>
            <textarea id="imp-preview" aria-label="${translate("Prévia do DBML")}" readonly spellcheck="false"></textarea></div>
        </div>
        <div class="mwarn" id="imp-warns" aria-live="polite" style="display:none"></div>
        <div class="mfooter">
          <span class="sum" id="imp-sum"></span><span class="grow"></span>
          <button class="btn ghost" id="imp-cancel" type="button">${translate("Cancelar")}</button>
          <button class="btn" id="imp-replace" type="button" disabled title="${translate("Substituir o esquema atual")}">${translate("Substituir")}</button>
          <button class="btn primary" id="imp-insert" type="button" disabled title="${translate("Acrescentar ao esquema atual")}">${translate("Inserir")}</button>
        </div>
      </div>`;
}

export class ImportSqlDialog extends WorkbenchPart {
  importConflicts(dbml: string): string[] {
    return dbml ? this.s.wasm?.import_conflicts?.(this.s.source, dbml) ?? [] : [];
  }

  openImportSqlModal(): void {
    new ImportSqlSession(this.ctx, new ImportSqlModel(this.s.importDialect, this.s.source)).open();
  }
}

class ImportSqlSession extends WorkbenchPart {
  private readonly bg: HTMLElement;
  private readonly sumEl: HTMLElement;
  private readonly fileInput: HTMLInputElement;
  private readonly pickBtn: HTMLButtonElement;
  private readonly sqlEl: HTMLTextAreaElement;
  private readonly previewEl: HTMLTextAreaElement;
  private readonly warnsEl: HTMLElement;
  private readonly cancelBtn: HTMLButtonElement;
  private readonly replaceBtn: HTMLButtonElement;
  private readonly insertBtn: HTMLButtonElement;
  private timer: number | undefined;

  constructor(ctx: WorkbenchContext, private readonly model: ImportSqlModel) {
    super(ctx);
    const bg = (this.bg = this.ctx.overlays.modal(dialogHtml(model), 'w820', 'top76'));
    this.sumEl = bg.querySelector('#imp-sum') as HTMLElement;
    this.fileInput = bg.querySelector('#imp-file') as HTMLInputElement;
    this.pickBtn = bg.querySelector('#imp-pick') as HTMLButtonElement;
    this.sqlEl = bg.querySelector('#imp-sql') as HTMLTextAreaElement;
    this.previewEl = bg.querySelector('#imp-preview') as HTMLTextAreaElement;
    this.warnsEl = bg.querySelector('#imp-warns') as HTMLElement;
    this.cancelBtn = bg.querySelector('#imp-cancel') as HTMLButtonElement;
    this.replaceBtn = bg.querySelector('#imp-replace') as HTMLButtonElement;
    this.insertBtn = bg.querySelector('#imp-insert') as HTMLButtonElement;
  }

  open(): void {
    this.bindInput();
    this.bindButtons();
    this.bindKeyboard();
    this.sqlEl.focus();
  }

  /** Converte pelo Wasm; sem o importador carregado, devolve um aviso. */
  private readonly runImport = (sql: string, dialect: ImportDialect, existing?: string): ImportSqlResult => {
    if (!this.s.wasm?.import_sql_ddl) {
      return { dbml: '', warnings: [{ line: 1, column: 1, message: translate("O importador SQL (Wasm) ainda não foi carregado.") }] };
    }
    // Bundle antigo sem `import_sql_ddl_into`: cai no import sem as tabelas do documento.
    if (existing !== undefined && this.s.wasm.import_sql_ddl_into) {
      return this.s.wasm.import_sql_ddl_into(sql, dialect, existing) as ImportSqlResult;
    }
    return this.s.wasm.import_sql_ddl(sql, dialect) as ImportSqlResult;
  };

  private syncView(): void {
    const model = this.model;
    const previewDbml = model.previewDbml();
    this.previewEl.value = previewDbml;
    const can = model.canApply();
    const conflicts = can ? this.ctx.importSql.importConflicts(model.dbml) : [];
    this.insertBtn.disabled = !can || conflicts.length > 0;
    this.replaceBtn.disabled = !can;
    this.replaceBtn.textContent = model.confirmReplace ? translate("Confirmar substituição?") : translate("Substituir");
    const nt = (previewDbml.match(/^\s*Table\s/gim) || []).length;
    const nr = (previewDbml.match(/\bref\s*:/gi) || []).length;
    this.sumEl.innerHTML = can
      ? `<span style="color:var(--ok);display:flex">${ICON('CircleCheck', 13)}</span>${nt} ${translate(nt === 1 ? 'tabela' : 'tabelas')} · ${nr} ${translate(nr === 1 ? 'relação detectada' : 'relações detectadas')}`
      : '';
    // conflitos de nome só importam ao inserir; Replace descarta o documento
    this.syncWarnings(model.confirmReplace ? [] : conflicts);
  }

  private syncWarnings(conflicts: string[]): void {
    const { model, warnsEl } = this;
    const previewWarnings = model.previewWarnings();
    if (model.tooLarge) {
      warnsEl.style.display = 'block';
      warnsEl.textContent = translate("A entrada excede o limite de 5 MB; divida o dump em arquivos menores.");
    } else if (previewWarnings.length || conflicts.length) {
      warnsEl.style.display = 'block';
      const warnings = previewWarnings.map((w) => `${w.line}:${w.column}: ${w.message}`);
      if (conflicts.length) warnings.push(translate('Já existem no modelo: {}.', conflicts.join(', ')));
      warnsEl.innerHTML = warnings.map((w) => `<div>${esc(w)}</div>`).join('');
    } else {
      warnsEl.style.display = 'none';
      warnsEl.textContent = '';
    }
  }

  private applyMode(mode: 'insert' | 'replace'): void {
    const model = this.model;
    if (model.sql !== this.sqlEl.value || !model.canApply() ||
        (mode === 'insert' && this.ctx.importSql.importConflicts(model.dbml).length)) return;
    if (mode === 'replace' && this.s.source.trim().length > 0 && !model.confirmReplace) {
      model.confirmReplace = true;
      this.syncView();
      return;
    }
    const next = model.buildMergedSource(this.s.source, mode);
    this.ctx.overlays.closeModal();
    this.ctx.doc.applyPatch(this.ctx.doc.fullReplace(next));
    if (mode === 'replace') {
      this.ctx.doc.relayout(true, false);
    } else {
      // append: quem já estava no canvas não se move; o wasm coloca os cartões novos
      // em área livre (layout::place_without_overlap)
      this.ctx.doc.computeScene();
      this.ctx.canvas.fit();
      this.ctx.doc.queueSaveLayout();
      this.ctx.render.scheduleRender();
    }
  }

  private async loadFile(f: File): Promise<void> {
    this.sqlEl.value = await f.text();
    this.model.setSql(this.sqlEl.value, this.runImport);
    this.syncView();
  }

  /** Texto digitado (com debounce), dialeto, arquivo escolhido ou solto. */
  private bindInput(): void {
    const { bg, sqlEl, fileInput } = this;
    sqlEl.addEventListener('input', () => {
      window.clearTimeout(this.timer);
      this.insertBtn.disabled = this.replaceBtn.disabled = true;
      this.timer = window.setTimeout(() => {
        this.model.setSql(sqlEl.value, this.runImport);
        this.syncView();
      }, PREVIEW_DEBOUNCE_MS);
    });
    bg.querySelectorAll<HTMLButtonElement>('[data-dialect]').forEach((b) =>
      b.addEventListener('click', () => {
        this.s.importDialect = b.dataset.dialect as ImportDialect;
        bg.querySelectorAll('[data-dialect]').forEach((o) => o.classList.toggle('on', o === b));
        this.model.setDialect(this.s.importDialect, this.runImport);
        this.syncView();
      })
    );
    (bg.querySelector('#imp-x') as HTMLButtonElement).addEventListener('click', () => this.ctx.overlays.closeModal());
    this.pickBtn.addEventListener('click', () => fileInput.click());
    fileInput.addEventListener('change', async () => {
      const f = fileInput.files?.[0];
      if (!f) return;
      await this.loadFile(f);
    });
    sqlEl.addEventListener('dragover', (e) => {
      e.preventDefault();
    });
    sqlEl.addEventListener('drop', async (e) => {
      const f = e.dataTransfer?.files?.[0];
      if (!f) return;
      e.preventDefault();
      await this.loadFile(f);
    });
  }

  private bindButtons(): void {
    this.cancelBtn.addEventListener('click', () => this.ctx.overlays.closeModal());
    this.insertBtn.addEventListener('click', () => this.applyMode('insert'));
    this.replaceBtn.addEventListener('click', () => this.applyMode('replace'));
  }

  /** Esc fecha; Tab circula entre os controles habilitados do modal. */
  private bindKeyboard(): void {
    const modalEl = this.bg.querySelector('.modal') as HTMLElement;
    modalEl.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        this.ctx.overlays.closeModal();
        return;
      }
      if (e.key === 'Tab') {
        const focusables = Array.from(
          modalEl.querySelectorAll<HTMLElement>('textarea, button:not([disabled])')
        );
        if (focusables.length === 0) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    });
  }
}
