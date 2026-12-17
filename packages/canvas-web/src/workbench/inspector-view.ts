/**
 * Inspetor de tabela/coluna/índice/relação/enum, controle de tabela de junção e autocompletar de tipos.
 */

import { detailOf, hasDetailOverride } from '../card-detail';
import { COLUMN_MOVE_ACT, DBML_2026_UI, FK_PICK, JUNCTION_ACTION, JUNCTION_INPUT_ID } from '../constants';
import { qualifiedEndpointTable, qualifiedTableName, type PropertyOwner, type Table } from '../types';
import { STANDARD_TYPES, getGlass } from '../glass';
import { t as translate } from '../i18n';
import { esc, ICON, IDENT } from './shared';
import { WorkbenchPart } from './part';
import {
  columnCardHtml,
  emptyHtml,
  enumHtml,
  fkPickHtml,
  groupButtonHtml,
  indexCardHtml,
  multiSelectHtml,
  refHtml,
  relationRowHtml,
  tableHtml,
} from './inspector-html';

/** Dono da propriedade gravado nos `data-*` do controle. */
export function propertyOwner(d: DOMStringMap): PropertyOwner {
  return {
    target_kind: d.kind as PropertyOwner['target_kind'],
    target: d.target!,
    column: d.col || undefined,
  };
}

export class InspectorView extends WorkbenchPart {
  private renderJunctionControl(left: string, right: string, primary: boolean): string {
    const active =
      this.s.junctionDraft &&
      this.s.junctionDraft.left === left &&
      this.s.junctionDraft.right === right;
    if (active && this.s.junctionDraft) {
      return `<div style="display:flex;flex-direction:column;gap:6px;width:100%">
        <input class="fld" id="${JUNCTION_INPUT_ID}" aria-label="${translate('Nome da tabela')}" value="${esc(this.s.junctionDraft.name)}">
        <div class="btnrow">
          <button class="btn primary" style="height:28px;font-size:12px" data-act="${JUNCTION_ACTION.CONFIRM}">${translate('Criar')}</button>
          <button class="btn" style="height:28px;font-size:12px" data-act="${JUNCTION_ACTION.CANCEL}">${translate('Cancelar')}</button>
        </div>
      </div>`;
    }
    const cls = primary ? 'btn primary' : 'btn';
    return `<button class="${cls}" style="height:30px;font-size:12px;justify-content:center;gap:6px;width:100%" data-act="${JUNCTION_ACTION.START}" data-left="${esc(left)}" data-right="${esc(right)}">${ICON('Link', 13)}${translate('Criar tabela associativa')}</button>`;
  }

  /** Abre o seletor de destino da FK de `table.col` e põe o foco no filtro (#239). */
  openFkPick(table: string, col: string, candidates: string[]): void {
    this.s.fkPick = { table, col, candidates };
    this.renderInspector();
    this.ctx.chrome.toast(translate('Escolha a tabela de destino da FK · Esc cancela'));
    (this.s.els['inspector'].querySelector(`#${FK_PICK.INPUT_ID}`) as HTMLInputElement | null)?.focus();
  }

  /** Cria a FK para a tabela escolhida; o seletor fecha. */
  chooseFkTarget(to: string): void {
    const pick = this.s.fkPick;
    if (!pick) return;
    this.closeFkPick();
    this.ctx.doc.dispatch({ action: 'add_fk_ref', payload: { table: pick.table, column: pick.col, to_table: to } });
  }

  /** Fecha o seletor sem criar nada. */
  cancelFkPick(): void {
    if (this.s.fkPick) this.closeFkPick();
  }

  /** Fecha o seletor (o filtro focado bloquearia o re-render) e devolve o foco ao botão FK. */
  private closeFkPick(): void {
    const pick = this.s.fkPick;
    const el = this.s.els['inspector'];
    const ae = document.activeElement as HTMLElement | null;
    if (ae && el.contains(ae)) ae.blur();
    this.s.fkPick = null;
    this.renderInspector();
    if (!pick) return;
    Array.from(el.querySelectorAll<HTMLElement>('[data-act="toggle-flag"][data-flag="fk"]'))
      .find((b) => b.dataset.table === pick.table && b.dataset.col === pick.col)
      ?.focus();
  }

  private fkPickOptions(): HTMLButtonElement[] {
    return Array.from(this.s.els['inspector'].querySelectorAll<HTMLButtonElement>(`[data-act="${FK_PICK.ACT_CHOOSE}"]`));
  }

  /** Esconde as tabelas que não contêm o texto do filtro (sem re-render, o foco fica no campo). */
  filterFkPick(input: HTMLInputElement): void {
    const q = input.value.trim().toLowerCase();
    for (const b of this.fkPickOptions()) b.hidden = !!q && !(b.dataset.to || '').toLowerCase().includes(q);
  }

  /** Teclado do filtro: Enter escolhe a primeira visível, ↓ desce para a lista, Esc cancela. */
  fkPickKey(e: KeyboardEvent): void {
    const first = this.fkPickOptions().find((b) => !b.hidden);
    if (e.key === 'Enter') {
      e.preventDefault(); e.stopPropagation();
      if (first) this.chooseFkTarget(first.dataset.to!);
    } else if (e.key === 'ArrowDown') {
      e.preventDefault(); e.stopPropagation();
      first?.focus();
    } else if (e.key === 'Escape') {
      e.preventDefault(); e.stopPropagation();
      this.cancelFkPick();
    }
  }

  confirmJunction(): void {
    const draft = this.s.junctionDraft;
    if (!draft) return;
    const inp = this.s.els['inspector'].querySelector(`#${JUNCTION_INPUT_ID}`) as HTMLInputElement | null;
    const raw = (inp?.value ?? draft.name).trim();
    const valid =
      !raw ||
      raw.split('.').every((seg) => seg.length > 0 && /^[A-Za-z0-9_]+$/.test(seg));
    if (!valid) {
      this.ctx.chrome.toast(translate('Nome de tabela inválido: use letras, números e _.'));
      return;
    }
    const lp = this.s.positions[draft.left];
    const rp = this.s.positions[draft.right];
    this.s.pendingPos =
      lp && rp ? { x: Math.round((lp.x + rp.x) / 2), y: Math.round((lp.y + rp.y) / 2) } : null;
    this.s.junctionDraft = null;
    this.s.selectedRef = null;
    const patch = this.ctx.doc.dispatch({
      action: 'create_junction_table',
      payload: {
        left_table: draft.left,
        right_table: draft.right,
        junction_name: raw || undefined,
      },
    });
    if (patch?.created_table) {
      this.ctx.doc.queueSaveLayout();
    }
  }

  renderInspector(): void {
    const el = this.s.els['inspector'];
    const sel = this.s.selection;
    const show = this.ctx.render.inspectorVisible();
    this.ctx.render.setShown(el, show, 'flex', 'Right');
    if (!show) return;
    if (this.s.fkPick && (sel.length !== 1 || sel[0] !== this.s.fkPick.table)) {
      this.s.fkPick = null;
      const focused = document.activeElement as HTMLElement | null;
      if (focused?.id === FK_PICK.INPUT_ID && el.contains(focused)) focused.blur();
    }
    // não recria o inspector enquanto o usuário digita num campo dele
    const ae = document.activeElement as HTMLElement | null;
    if (ae && el.contains(ae) && ae.tagName === 'INPUT' && !this.s.focusCol) return;
    if (sel.length > 1) {
      this.s.fkPick = null;
      el.innerHTML = this.multiSelectInspector(sel);
      return;
    }
    const t = sel.length === 1 ? this.s.schema.tables.find((x) => qualifiedTableName(x) === sel[0]) : undefined;
    if (!t) {
      this.s.fkPick = null;
      el.innerHTML = this.enumInspector() ?? this.refInspector() ?? emptyHtml();
      return;
    }
    el.innerHTML = this.tableInspector(t);
    this.focusPendingColumn(el);
    this.focusMovedColumn(el, qualifiedTableName(t));
  }

  private multiSelectInspector(sel: string[]): string {
    const rows = sel
      .map((n) => {
        const grp = this.s.schema.groups.find((x) => x.tables.includes(n));
        return `<div class="mrow" data-act="focus-table" data-table="${esc(n)}"><span style="color:${this.ctx.world.tint(n) || 'var(--accent)'};display:flex">${ICON('Table2', 13)}</span><span>${esc(n)}</span><span class="g">${grp ? esc(grp.name) : translate('sem grupo')}</span></div>`;
      })
      .join('');
    const junctionHtml = sel.length === 2 ? this.renderJunctionControl(sel[0], sel[1], false) : '';
    return multiSelectHtml(rows, sel.length, junctionHtml);
  }

  /** Enum selecionado (se ainda existir na cena). */
  private enumInspector(): string | null {
    if (!this.s.selectedEnum) return null;
    const ev = this.s.scene?.enums?.find((x) => x.name === this.s.selectedEnum);
    return ev ? enumHtml(ev, this.glass().accent) : null;
  }

  /** Relação selecionada (em qualquer sentido), se ainda existir no esquema. */
  private refInspector(): string | null {
    const sr = this.s.selectedRef;
    if (!sr) return null;
    const r = this.s.schema.refs.find(
      (x) =>
        (qualifiedEndpointTable(x.from) === sr.from_table &&
          x.from.column === sr.from_col &&
          qualifiedEndpointTable(x.to) === sr.to_table &&
          x.to.column === sr.to_col) ||
        (qualifiedEndpointTable(x.from) === sr.to_table &&
          x.from.column === sr.to_col &&
          qualifiedEndpointTable(x.to) === sr.from_table &&
          x.to.column === sr.from_col)
    );
    if (!r) return null;
    const junction = r.kind === 'ManyToMany' ? this.renderJunctionControl(qualifiedEndpointTable(r.from), qualifiedEndpointTable(r.to), true) : '';
    return refHtml(r, junction);
  }

  private glass(): ReturnType<typeof getGlass> {
    return getGlass(this.s.prefs.mode, 1, this.s.prefs.translucent);
  }

  private tableInspector(t: Table): string {
    const tq = qualifiedTableName(t);
    if (this.s.openColTable !== tq) {
      this.s.openColTable = tq;
      this.s.openCol = t.columns[1]?.name ?? t.columns[0]?.name ?? null;
      this.s.fkPick = null;
    } else if (this.s.openCol && !t.columns.some((c) => c.name === this.s.openCol)) {
      this.s.openCol = null;
      this.s.fkPick = null;
    }
    if (this.s.fkPick && (this.s.fkPick.table !== tq || this.s.fkPick.col !== this.s.openCol)) {
      this.s.fkPick = null;
    }
    const g = this.glass();
    const grp = this.s.schema.groups.find((x) => x.tables.includes(tq));
    const grpCol = grp ? this.s.scene?.groups.find((x) => x.name === grp.name)?.color || g.accent : g.accent;
    const refs = this.s.schema.refs.filter((r) => qualifiedEndpointTable(r.from) === tq || qualifiedEndpointTable(r.to) === tq);
    const fkSet = new Set(this.s.scene?.tables.find((x) => x.name === tq)?.fk_columns || []);
    const recordsPage =
      this.s.wasm?.query_records?.(this.s.source, tq, 0, DBML_2026_UI.RECORDS_PAGE_SIZE) ?? null;
    const detailCfg = this.ctx.doc.detailLevels();
    const detailInfo =
      this.s.diff.status === 'off'
        ? { effective: detailOf(detailCfg, tq), overridden: hasDetailOverride(detailCfg, tq) }
        : null;
    return tableHtml({
      tq,
      table: t,
      tileCol: this.ctx.world.tint(tq) || g.accent,
      groupName: grp ? grp.name : null,
      groupProperties: grp?.properties,
      groupHtml: groupButtonHtml(tq, grp ? { name: grp.name, color: grpCol } : null),
      detail: detailInfo,
      cols: t.columns
        .map((c, i) => {
          const canUp = !c.origin && i > 0 && !t.columns[i - 1].origin;
          const canDown = !c.origin && i + 1 < t.columns.length && !t.columns[i + 1].origin;
          const pick = this.s.fkPick;
          const fkPick = pick && pick.table === tq && pick.col === c.name ? fkPickHtml(pick.candidates) : '';
          return columnCardHtml(tq, c, !!c.fk || fkSet.has(c.name), this.s.openCol === c.name, canUp, canDown, fkPick);
        })
        .join(''),
      indexes: (t.indexes || []).map((ix, idx) => indexCardHtml(tq, t.columns, ix, idx)).join(''),
      rels: refs.map((r) => relationRowHtml(tq, r)).join(''),
      refCount: refs.length,
      recordsPage,
    });
  }

  /** Depois de mover uma coluna, o foco volta ao botão da mesma coluna (ou ao outro, se este chegou na ponta). */
  private focusMovedColumn(el: HTMLElement, table: string): void {
    const moved = this.s.focusColMove;
    if (!moved) return;
    this.s.focusColMove = null;
    const buttons = Array.from(el.querySelectorAll<HTMLButtonElement>(`[data-act="${COLUMN_MOVE_ACT}"]`))
      .filter((b) => b.dataset.table === table && b.dataset.col === moved.column);
    const same = buttons.find((b) => (b.dataset.up === '1') === moved.up && !b.disabled);
    (same ?? buttons.find((b) => !b.disabled))?.focus();
  }

  /** Coluna recém-criada: foca e seleciona o nome no cartão aberto. */
  private focusPendingColumn(el: HTMLElement): void {
    if (!this.s.focusCol) return;
    const [ft, fc] = this.s.focusCol;
    this.s.focusCol = null;
    const inp = el.querySelector(`[data-edit="colname"][data-table="${CSS.escape(ft)}"][data-col="${CSS.escape(fc)}"]`) as HTMLInputElement | null;
    inp?.focus();
    inp?.select();
  }

  onInspectorChange(t: HTMLInputElement): void {
    const kind = t.dataset.edit;
    if (!kind) return;
    const val = t.value.trim();
    const orig = t.dataset.orig || '';
    if (val === orig) return;
    if (kind === 'coldefault') {
      this.ctx.doc.dispatch({
        action: 'set_column_default',
        payload: { table: t.dataset.table!, column: t.dataset.col!, default_value: val || null },
      });
      return;
    }
    if (kind === 'colcheck') {
      this.ctx.doc.dispatch({
        action: 'set_column_check',
        payload: { table: t.dataset.table!, column: t.dataset.col!, check: val || null },
      });
      return;
    }
    if (kind === 'colnote') {
      this.ctx.doc.dispatch({
        action: 'set_column_note',
        payload: { table: t.dataset.table!, column: t.dataset.col!, note: val || null },
      });
      return;
    }
    if (kind === 'tablenote') {
      this.ctx.doc.dispatch({
        action: 'set_table_note',
        payload: { table: t.dataset.table!, note: val || null },
      });
      return;
    }
    if (kind === 'idxname') {
      const tb = this.s.schema.tables.find((x) => x.name === t.dataset.table!);
      const idxNum = parseInt(t.dataset.idx!, 10);
      const ix = tb?.indexes?.[idxNum];
      if (!ix) return;
      this.ctx.doc.dispatch({
        action: 'update_index',
        payload: {
          table: t.dataset.table!,
          index_idx: idxNum,
          index: { ...ix, name: val || null },
        },
      });
      return;
    }
    if (kind === DBML_2026_UI.EDIT_PROP_KEY || kind === DBML_2026_UI.EDIT_PROP_VALUE) {
      const owner = propertyOwner(t.dataset);
      const patch = this.ctx.doc.dispatch(
        kind === DBML_2026_UI.EDIT_PROP_KEY
          ? { action: 'rename_custom_property', payload: { ...owner, old_key: t.dataset.key!, new_key: val } }
          : { action: 'set_custom_property', payload: { ...owner, key: t.dataset.key!, value: val } }
      );
      if (!patch) {
        t.value = orig;
        if (kind === DBML_2026_UI.EDIT_PROP_KEY) {
          this.ctx.chrome.toast(translate('Chave inválida: vazia, reservada ou já usada.'));
        }
      }
      return;
    }
    if (kind === DBML_2026_UI.EDIT_RECORD_CELL) {
      this.ctx.doc.dispatch({
        action: 'update_record_cell',
        payload: {
          table: t.dataset.table!,
          row_index: parseInt(t.dataset.idx!, 10),
          column_index: parseInt(t.dataset.cell!, 10),
          input: val,
        },
      });
      return;
    }
    if (kind !== 'coltype' && !IDENT.test(val)) {
      this.ctx.chrome.toast(translate("Nome inválido: use letras, números e _."));
      t.value = orig;
      return;
    }
    if (!val) { t.value = orig; return; }
    if (kind === 'enum') {
      this.ctx.doc.dispatch({ action: 'rename_enum', payload: { old_name: t.dataset.enum!, new_name: val } });
      return;
    }
    if (kind === 'enumval') {
      this.ctx.doc.dispatch({
        action: 'rename_enum_value',
        payload: { enum_name: t.dataset.enum!, old_value: orig, new_value: val },
      });
      return;
    }
    const table = t.dataset.table!;
    if (kind === 'table') this.ctx.doc.dispatch({ action: 'rename_table', payload: { old_name: table, new_name: val } });
    else if (kind === 'colname') {
      if (this.s.openCol === t.dataset.col) this.s.openCol = val;
      this.ctx.doc.dispatch({ action: 'rename_column', payload: { table, old_name: t.dataset.col!, new_name: val } });
    } else this.ctx.doc.dispatch({ action: 'set_column_type', payload: { table, column: t.dataset.col!, ty: val } });
  }

  suggest(t: HTMLInputElement): void {
    if (!t || t.dataset?.edit !== 'coltype') return;
    this.s.wb.querySelectorAll('.suggest').forEach((n) => n.remove());
    const q = t.value.trim().toLowerCase();
    const opts: Array<[string, string]> = [];
    for (const [ty, d] of STANDARD_TYPES) if (!q || ty.toLowerCase().includes(q)) opts.push([ty, d]);
    for (const en of this.s.enums) if (!q || en.toLowerCase().includes(q)) opts.push([en, translate("enumeração")]);
    if (!opts.length) return;
    const box = document.createElement('div');
    box.className = 'suggest';
    box.innerHTML = `<div class="hh"><span>${translate("Sugestões")}</span><span>Esc</span></div>` +
      opts.slice(0, 8).map(([ty, d]) => `<div class="op" data-ty="${esc(ty)}"><span>${esc(ty)}</span><small>${esc(translate(d))}</small></div>`).join('');
    const r = t.getBoundingClientRect();
    box.style.left = Math.max(8, Math.min(r.left, window.innerWidth - 230)) + 'px';
    box.style.top = r.bottom + 2 + 'px';
    // mousedown + preventDefault: aplica o tipo ANTES do blur do input salvar o texto incompleto
    box.addEventListener('mousedown', (e) => {
      const op = (e.target as HTMLElement).closest('.op') as HTMLElement | null;
      if (!op) return;
      e.preventDefault();
      box.remove();
      this.ctx.doc.dispatch({ action: 'set_column_type', payload: { table: t.dataset.table!, column: t.dataset.col!, ty: op.dataset.ty! } });
    });
    this.s.wb.appendChild(box);
  }
}
