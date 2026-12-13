/**
 * Marcação do inspetor (funções puras: dados → HTML). Uma função por painel —
 * multisseleção, enum, relação, vazio e tabela (com cartões de coluna, índice e relação).
 */

import { COLUMN_PRESET_ACTIONS } from '../actions';
import { DBML_2026_UI } from '../constants';
import { TABLE_COLORS, hexWithAlpha } from '../glass';
import { t as translate } from '../i18n';
import { IconName } from '../icons';
import { qualifiedEndpointTable, type Column, type EnumVisual, type IndexDef, type IndexType, type RecordsPage, type Ref, type RefAction, type RefKind, type Table } from '../types';
import { esc, ICON } from './shared';

const REF_KINDS: Array<[RefKind, string]> = [
  ['ManyToOne', 'N:1 (>)'],
  ['OneToMany', '1:N (<)'],
  ['OneToOne', '1:1 (-)'],
  ['ManyToMany', 'N:N (<>)'],
];
const REF_ACTIONS: Array<[RefAction | '', string]> = [
  ['', 'Nenhuma'],
  ['no_action', 'sem ação'],
  ['restrict', 'restringir'],
  ['cascade', 'cascata'],
  ['set_null', 'definir nulo'],
  ['set_default', 'definir padrão'],
];
const INDEX_TYPES: Array<[IndexType | '', string]> = [
  ['', 'padrão'],
  ['b_tree', 'btree'],
  ['hash', 'hash'],
  ['gin', 'gin'],
  ['gist', 'gist'],
];
const CARDINALITY: Record<RefKind, string> = { ManyToOne: 'N:1', OneToMany: '1:N', OneToOne: '1:1', ManyToMany: 'N:N' };
const FLAG_LABEL: Record<string, string> = { pk: 'Chave primária', fk: 'Chave estrangeira', 'not null': 'Obrigatório', unique: 'Único' };

export const inspHead = (): string =>
  `<div class="phead">${translate("Propriedades")}<span class="grow"></span><button class="ib sm" data-act="ToggleInspector" title="${translate("Ocultar inspector · Ctrl+I")}">${ICON('ChevronsRight', 14)}</button></div>`;
const lab = (t: string, right = '') => `<div class="ilabel"><span>${translate(t)}</span>${right}</div>`;
const cnt = (n: number) => `<span class="cnt-mono">${n}</span>`;
const trash = (attrs: string, title: string, size = 13) =>
  `<button class="ib sm" ${attrs} title="${translate(title)}">${ICON('Trash', size)}</button>`;

/** Várias tabelas selecionadas: lista, agrupar, junção (com 2) e excluir. */
export function multiSelectHtml(rows: string, count: number, junctionHtml: string): string {
  return `${inspHead()}
        <div class="ident" style="gap:12px">
          <div class="multi-ic"><div class="back"></div><div class="front"><span style="color:var(--accent);display:flex">${ICON('Copy', 13)}</span></div></div>
          <div class="id-col"><div class="ititle">${translate('{} tabelas', count)}</div><div class="isub">${translate("Shift+clique adiciona ou remove")}</div></div>
        </div>
        <div class="colsec" style="padding:4px 8px 12px">
          <div class="isec-hd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span>${translate("TABELAS")}</span><span class="pill">${count}</span></div>
          ${rows}
        </div>
        <div class="isec" style="padding:14px;gap:6px">
          <button class="btn primary" style="height:32px;font-size:12.5px;justify-content:center;gap:8px;width:100%" data-act="GroupSelection">${ICON('Layers', 14)}${translate("Agrupar seleção")}<span class="mono" style="font-size:10.5px;opacity:.75">Ctrl G</span></button>
          ${junctionHtml}
        </div>
        <div class="grow" style="border-top:1px solid var(--edge-soft)"></div>
        <div class="ifoot"><button class="btn danger" data-act="DeleteSelection">${ICON('Trash', 13)}${translate('Excluir {} tabelas', count)}</button></div>`;
}

export function enumHtml(ev: EnumVisual, accent: string): string {
  const valsHtml = ev.values
    .map(
      (v, idx) => `<div class="evrow">
            <input class="fld" style="flex:1" data-edit="enumval" data-enum="${esc(ev.name)}" data-orig="${esc(v)}" value="${esc(v)}">
            <button class="ib sm" data-act="enum-move" data-enum="${esc(ev.name)}" data-val="${esc(v)}" data-up="1" ${idx === 0 ? 'disabled' : ''} title="${translate("Mover para cima")}">↑</button>
            <button class="ib sm" data-act="enum-move" data-enum="${esc(ev.name)}" data-val="${esc(v)}" data-up="0" ${idx + 1 === ev.values.length ? 'disabled' : ''} title="${translate("Mover para baixo")}">↓</button>
            ${trash(`data-act="enum-delval" data-enum="${esc(ev.name)}" data-val="${esc(v)}"`, 'Excluir valor')}
          </div>`
    )
    .join('');
  const refsHtml = ev.referenced_by.length
    ? ev.referenced_by
        .map(
          (tb) => `<div class="mrow" data-act="focus-table" data-table="${esc(tb)}"><span style="color:var(--accent);display:flex">${ICON('Table2', 13)}</span>${esc(tb)}</div>`
        )
        .join('')
    : `<span class="isub">${translate("Nenhuma coluna referencia este enum")}</span>`;
  return `${inspHead()}
          <div class="ident">
            <div class="tile" style="background:${hexWithAlpha(accent, 0.16)}"><span style="color:var(--accent);display:flex">${ICON('List', 15)}</span></div>
            <div class="id-col">
              <input class="fld big" id="insp-name" aria-label="${translate('Nome do enum')}" data-edit="enum" data-enum="${esc(ev.name)}" data-orig="${esc(ev.name)}" value="${esc(ev.name)}">
              <span class="isub">${translate('Enum · {} valores · F2 para renomear', ev.values.length)}</span>
            </div>
          </div>
          <div class="isec">${lab('VALORES', `<button class="ib sm" data-act="enum-addval" data-enum="${esc(ev.name)}" title="${translate("Adicionar valor")}">${ICON('Plus', 13)}</button>`)}${valsHtml}</div>
          <div class="isec tight">${lab('REFERENCIADO POR', cnt(ev.referenced_by.length))}${refsHtml}</div>
          <div class="grow" style="border-top:1px solid var(--edge-soft)"></div>
          <div class="ifoot"><button class="btn danger" data-act="enum-del" data-enum="${esc(ev.name)}">${ICON('Trash', 13)}${translate('Excluir enum')}</button></div>`;
}

/** Relação selecionada; `junctionControl` só aparece em N:N. */
export function refHtml(r: Ref, junctionControl: string): string {
  const cardBtns = REF_KINDS
    .map(([k, label]) => `<button class="chip ${r.kind === k ? 'on' : ''}" data-act="update-ref-kind" data-kind="${k}">${translate(label)}</button>`)
    .join('');
  const mkActionBtns = (act: 'update-ref-del' | 'update-ref-upd', cur: string) =>
    REF_ACTIONS
      .map(([val, label]) => `<button class="chip ${cur === val ? 'on' : ''}" data-act="${act}" data-val="${val}">${translate(label)}</button>`)
      .join('');
  const junctionSec = r.kind === 'ManyToMany' ? `<div class="isec">${lab('TABELA ASSOCIATIVA')}${junctionControl}</div>` : '';
  return `${inspHead()}
          <div class="isec tight">${lab('RELAÇÃO')}
          <div class="ititle mono" style="font-size:15px">${esc(qualifiedEndpointTable(r.from))}.${esc(r.from.column)}</div>
          <span class="isub mono">→ ${esc(qualifiedEndpointTable(r.to))}.${esc(r.to.column)}</span></div>
          <div class="isec">${lab('CARDINALIDADE')}<div class="btnrow">${cardBtns}</div></div>
          ${junctionSec}
          <div class="isec">${lab('AO EXCLUIR')}<div class="btnrow">${mkActionBtns('update-ref-del', r.on_delete || '')}</div></div>
          <div class="isec">${lab('AO ATUALIZAR')}<div class="btnrow">${mkActionBtns('update-ref-upd', r.on_update || '')}</div></div>
          <div class="grow" style="border-top:1px solid var(--edge-soft)"></div>
          <div class="ifoot"><button class="btn danger" data-act="del-selected-ref">${ICON('Trash', 13)}${translate("Excluir relação e coluna FK")}</button></div>`;
}

export function emptyHtml(): string {
  const kb = (l: string, k: string) => `<div class="kbrow"><span>${translate(l)}</span><kbd>${k}</kbd></div>`;
  return `${inspHead()}<div class="isec">${lab('NADA SELECIONADO')}
        <div class="hint">${translate("Clique em uma tabela para ver colunas, cor, grupo e relações. Shift+clique seleciona várias.")}</div></div>
        <div class="isec tight">${kb('Selecionar', 'V')}${kb('Mover a vista', 'H')}${kb('Ajustar à tela', 'Shift+1')}${kb('Agrupar seleção', 'Ctrl+G')}${kb('Editor DBML', 'Ctrl+E')}${kb('Todos os comandos', 'Ctrl+K')}</div>`;
}

function colorSwatches(tq: string, color: string | null | undefined): string {
  const cur = (color || '').toLowerCase();
  return (
    TABLE_COLORS.map(
      ([l, h]) =>
        `<button class="${cur === h ? 'on' : ''}" title="${translate(l)}" style="background:${h};--ring:${h}" data-act="set-color" data-table="${esc(tq)}" data-color="${h}"></button>`
    ).join('') +
    `<button class="none" title="${translate("Sem cor")}" data-act="set-color" data-table="${esc(tq)}" data-color=""></button>`
  );
}

const editAttrs = (tq: string, kind: string, c: string, orig: string) =>
  `data-edit="${kind}" data-table="${esc(tq)}" data-col="${esc(c)}" data-orig="${esc(orig)}" value="${esc(orig)}" `;

function columnFlags(tq: string, c: Column, isFk: boolean): string {
  return (
    [
      ['PK', 'pk', c.pk],
      ['FK', 'fk', isFk],
      ['NN', 'not null', c.not_null],
      ['UQ', 'unique', c.unique],
    ] as Array<[string, string, boolean]>
  )
    .map(
      ([l, f, on]) =>
        `<button class="flag ${on ? 'on' : ''}" data-act="toggle-flag" data-table="${esc(tq)}" data-col="${esc(c.name)}" data-flag="${f}" data-on="${on ? 1 : 0}" aria-pressed="${on}" aria-label="${translate(FLAG_LABEL[f] || f)}">${l}</button>`
    )
    .join('');
}

function columnBody(tq: string, c: Column, isFk: boolean): string {
  const dt = (kind: string, orig: string) => editAttrs(tq, kind, c.name, orig);
  return `<div class="col-body">
              <span class="clbl">${translate("Tipo")}</span>
              <div class="tywrap"><input class="fld tyf" aria-label="${translate('Tipo')}" ${dt('coltype', c.ty)}><span class="chev">${ICON('ChevronDown', 11)}</span></div>
              <span class="clbl">Flags</span>
              <div class="flags">${columnFlags(tq, c, isFk)}</div>
              <span class="clbl">${translate("Padrão")}</span>
              <input class="fld" placeholder="${translate("nenhum")}" ${dt('coldefault', c.default_value || '')}>
              <span class="clbl">Check</span>
              <div style="display:flex;align-items:center;gap:4px">
                <input class="fld" placeholder="${translate("expressão…")}" ${dt('colcheck', c.check || '')}>
                <button class="ib sm" data-act="del-col" data-table="${esc(tq)}" data-col="${esc(c.name)}" title="${translate("Excluir coluna")}">${ICON('Trash', 13)}</button>
              </div>
              <span class="clbl">${translate("Nota")}</span>
              <input class="fld" placeholder="${translate("adicionar nota…")}" ${dt('colnote', c.note || '')}>
              ${
                c.origin
                  ? `<span class="clbl">Partial</span>
                     <div style="display:flex;align-items:center;gap:4px;flex-wrap:wrap">
                       <span class="pill">~${esc(c.origin)}</span>
                       <button class="chip" data-act="${DBML_2026_UI.ACT_DEL_INH_COL}" data-table="${esc(tq)}" data-col="${esc(c.name)}" data-from-partial="1">${translate('Remover do partial')}</button>
                       <button class="chip" data-act="${DBML_2026_UI.ACT_DEL_INH_COL}" data-table="${esc(tq)}" data-col="${esc(c.name)}" data-from-partial="0">${translate('Ocultar só aqui')}</button>
                     </div>`
                  : ''
              }
            </div>`;
}

/** Cartão de coluna; aberto (`open`) mostra tipo, flags, padrão, check e nota editáveis. */
export function columnCardHtml(tq: string, c: Column, isFk: boolean, open: boolean): string {
  const icName: IconName = c.pk ? 'KeyRound' : isFk ? 'Link' : 'Dot';
  const icCol = c.pk ? 'var(--accent)' : isFk ? 'var(--link)' : 'var(--faint)';
  const marks = [c.not_null && 'NN', c.unique && 'UQ'].filter(Boolean).join(' ');
  const nameCell = open
    ? `<input class="fld bare nmf" aria-label="${translate('Nome da coluna')}" ${editAttrs(tq, 'colname', c.name, c.name)}>`
    : `<span class="cnm">${esc(c.name)}</span>`;
  const body = open ? columnBody(tq, c, isFk) : '';
  return `<div class="colcard ${open ? 'open' : ''}">
          <div class="col-top" ${open ? 'role="group"' : 'role="button" aria-expanded="false"'} tabindex="0" data-act="toggle-col" data-col="${esc(c.name)}">
            <span style="color:var(--faint);display:flex">${ICON('GripVertical', 12)}</span>
            <span style="width:14px;display:flex;justify-content:center;color:${icCol};flex:none">${ICON(icName, 12)}</span>
            ${nameCell}
            ${marks ? `<span class="cmarks">${marks}</span>` : ''}
            <span class="cty">${esc(c.ty)}</span>
          </div>
          ${body}
        </div>`;
}

export function indexCardHtml(tq: string, columns: Column[], ix: IndexDef, idx: number): string {
  const activeCols = new Set((ix.columns || []).filter((ic) => ic.kind === 'column').map((ic) => ic.value));
  const colChips = columns
    .map(
      (c) =>
        `<button class="chip ${activeCols.has(c.name) ? 'on' : ''}" data-act="idx-toggle-col" data-table="${esc(tq)}" data-idx="${idx}" data-col="${esc(c.name)}">${esc(c.name)}</button>`
    )
    .join('');
  const typeBtns = INDEX_TYPES
    .map(
      ([val, label]) =>
        `<button class="chip ${(ix.index_type || '') === val ? 'on' : ''}" data-act="idx-set-type" data-table="${esc(tq)}" data-idx="${idx}" data-type="${val}">${translate(label)}</button>`
    )
    .join('');
  return `<div class="ixcard">
          <div class="ixln" style="flex-wrap:nowrap">
            <input class="fld" placeholder="${translate("nome do índice (opcional)")}" data-edit="idxname" data-table="${esc(tq)}" data-idx="${idx}" data-orig="${esc(ix.name || '')}" value="${esc(ix.name || '')}">
            ${trash(`data-act="del-index" data-table="${esc(tq)}" data-idx="${idx}"`, 'Excluir índice')}
          </div>
          <div class="ixln"><span class="lb">Cols</span>${colChips}</div>
          <div class="ixln"><span class="lb">${translate("Tipo")}</span>${typeBtns}</div>
          <div class="ixln"><span class="lb">${translate("Modo")}</span>
            <button class="chip ${ix.unique ? 'on' : ''}" data-act="idx-toggle-flag" data-table="${esc(tq)}" data-idx="${idx}" data-flag="unique" title="${translate("Índice único")}">${translate("único")}</button>
            <button class="chip ${ix.pk ? 'on' : ''}" data-act="idx-toggle-flag" data-table="${esc(tq)}" data-idx="${idx}" data-flag="pk" title="${translate("Chave primária composta")}">${translate("primário")}</button>
          </div>
        </div>`;
}

export function relationRowHtml(tq: string, r: Ref): string {
  const fq = qualifiedEndpointTable(r.from);
  const tqEnd = qualifiedEndpointTable(r.to);
  const out = fq === tq;
  const aTxt = out ? r.from.column : fq;
  const bTxt = out ? `${tqEnd}.${r.to.column}` : r.to.column;
  return `<div class="irel">
          <span style="color:var(--accent);display:flex">${ICON(out ? 'ArrowUpRight' : 'ArrowDownLeft', 13)}</span>
          <span style="overflow:hidden;text-overflow:ellipsis">${esc(aTxt)}</span>
          <span style="color:var(--faint)">${CARDINALITY[r.kind]}</span>
          <span class="tx">${esc(bTxt)}</span>
          <button class="del-fk" data-act="del-ref" data-from-table="${esc(fq)}" data-from-col="${esc(r.from.column)}" data-to-table="${esc(tqEnd)}" data-to-col="${esc(r.to.column)}" title="${translate("Excluir relação e coluna FK")}">${translate('Excluir FK')}</button>
        </div>`;
}

export function groupButtonHtml(tq: string, group: { name: string; color: string } | null): string {
  return group
    ? `<button class="grp-sel" data-act="menu:table-group" data-table="${esc(tq)}" title="${translate("Alterar ou remover grupo")}"><span style="color:${group.color};display:flex">${ICON('Layers', 13)}</span><span class="nm">${esc(group.name)}</span><span class="grow"></span><span style="color:var(--faint);display:flex">${ICON('ChevronsUpDown', 12)}</span></button>`
    : `<button class="grp-empty" data-act="menu:table-group" data-table="${esc(tq)}" title="${translate("Escolher grupo")}"><span>${translate("Sem grupo")}</span><span class="grow"></span><span class="mono" style="font-size:10.5px">Ctrl G</span></button>`;
}

/** Partes já renderizadas do inspetor de tabela. */
export interface TableSections {
  tq: string;
  table: Table;
  tileCol: string;
  groupName: string | null;
  groupHtml: string;
  cols: string;
  indexes: string;
  rels: string;
  refCount: number;
  recordsPage: RecordsPage | null;
}

export function tableHtml(p: TableSections): string {
  const { tq, table: t, tileCol } = p;
  const indexCount = (t.indexes || []).length;
  const propEntries = Object.values(t.properties || {});
  const propsHtml = propEntries.length
    ? propEntries
        .map(
          (pr) =>
            `<div class="irel"><span class="mono" style="flex:1;overflow:hidden;text-overflow:ellipsis">${esc(pr.key)} = ${esc(pr.value)}</span><button class="ib sm" data-act="${DBML_2026_UI.ACT_DEL_PROP}" data-table="${esc(tq)}" data-key="${esc(pr.key)}" title="${translate('Remover propriedade')}">×</button></div>`
        )
        .join('')
    : `<span class="isub" style="font-size:12px;white-space:normal">${translate('Sem propriedades customizadas')}</span>`;
  const recPage = p.recordsPage;
  const recCount = t.record_count ?? recPage?.total_rows ?? 0;
  let recordsHtml = `<span class="isub" style="font-size:12px;white-space:normal">${translate('Sem dados de exemplo (Records)')}</span>`;
  if (recPage) {
    const overLimit =
      recPage.total_rows > DBML_2026_UI.RECORDS_DISPLAY_LIMIT
        ? `<button class="chip" data-act="${DBML_2026_UI.ACT_OPEN_EDITOR_RECORDS}">${translate('Muitas linhas — abrir no editor de texto')}</button>`
        : '';
    const hdr = `<div class="mono" style="font-size:10.5px;color:var(--muted);overflow:hidden;text-overflow:ellipsis">${esc(recPage.columns.join(' | '))}</div>`;
    const rowsHtml = recPage.rows
      .map(
        (row, ri) =>
          `<div class="irel"><span class="mono" style="flex:1;overflow:hidden;text-overflow:ellipsis">${esc(row.map((v) => v.raw).join(' | '))}</span><button class="ib sm" data-act="${DBML_2026_UI.ACT_DEL_REC}" data-table="${esc(tq)}" data-idx="${ri}" title="${translate('Excluir linha')}">×</button></div>`
      )
      .join('');
    recordsHtml = `${overLimit}${hdr}${rowsHtml}`;
  }
  return `${inspHead()}
      <div class="ident">
        <div class="tile" style="background:${hexWithAlpha(tileCol, 0.16)}"><span style="color:${tileCol};display:flex">${ICON('Table2', 15)}</span></div>
        <div class="id-col">
          <input class="fld big" id="insp-name" aria-label="${translate('Nome da tabela')}" data-edit="table" data-table="${esc(tq)}" data-orig="${esc(tq)}" value="${esc(tq)}">
          <span class="isub">${translate('Tabela · {} · F2 para renomear', p.groupName !== null ? esc(p.groupName) : translate('sem grupo'))}</span>
        </div>
      </div>
      <div class="isec">
        <div class="isec-hd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span>${translate("GERAL")}</span></div>
        <div class="gen-row"><span class="glbl">${translate("Grupo")}</span>${p.groupHtml}</div>
        <div class="gen-row"><span class="glbl">${translate("Cor")}</span><div class="sw">${colorSwatches(tq, t.color)}</div></div>
        <div class="gen-row"><span class="glbl">${translate("Nota")}</span><input class="fld" style="flex:1;min-width:0" placeholder="${translate("adicionar nota…")}" data-edit="tablenote" data-table="${esc(tq)}" data-orig="${esc(t.note || '')}" value="${esc(t.note || '')}"></div>
      </div>
      <div class="colsec">
        <div class="isec-hd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span>${translate("COLUNAS")}</span><span class="pill">${t.columns.length}</span><span class="grow"></span><button class="ib sm" data-act="add-col" data-table="${esc(tq)}" title="${translate("Adicionar coluna")}">${ICON('Plus', 14)}</button></div>
        ${p.cols}
        <div class="presets">${COLUMN_PRESET_ACTIONS.map((pr) => `<button class="preset" data-act="${pr.action}" title="${translate('Adicionar colunas {}', pr.label)}">${ICON('Plus', 11)}${pr.label}</button>`).join('')}</div>
      </div>
      <div class="isec tight">
        <div class="isec-hd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span>${translate("ÍNDICES")}</span><span class="pill">${indexCount}</span><span class="grow"></span><button class="ib sm" data-act="add-index" data-table="${esc(tq)}" title="${translate("Adicionar índice")}">${ICON('Plus', 14)}</button></div>
        ${p.indexes || `<span class="isub" style="font-size:12px;white-space:normal">${translate("Sem índices · a chave primária é indexada automaticamente")}</span>`}
      </div>
      <div class="isec tight">
        <div class="isec-hd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span>${translate("RELAÇÕES")}</span><span class="pill">${p.refCount}</span></div>
        ${p.rels || `<span class="isub" style="font-size:12px;white-space:normal">${translate("Sem relações · arraste de uma coluna para outra tabela")}</span>`}
      </div>
      <div class="isec tight">
        <div class="isec-hd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span>${translate("PROPRIEDADES")}</span><span class="pill">${propEntries.length}</span><span class="grow"></span><button class="ib sm" data-act="${DBML_2026_UI.ACT_ADD_PROP}" data-table="${esc(tq)}" title="${translate("Adicionar propriedade")}">${ICON('Plus', 14)}</button></div>
        ${propsHtml}
      </div>
      <div class="isec tight">
        <div class="isec-hd"><span style="color:var(--faint);display:flex">${ICON('ChevronDown', 13)}</span><span>${translate("DADOS")}</span><span class="pill">${recCount}</span><span class="grow"></span><button class="ib sm" data-act="${DBML_2026_UI.ACT_ADD_REC}" data-table="${esc(tq)}" title="${translate("Adicionar linha")}">${ICON('Plus', 14)}</button></div>
        ${recordsHtml}
      </div>
      <div class="grow" style="border-top:1px solid var(--edge-soft)"></div>
      <div class="ifoot"><button class="btn danger" data-act="DeleteSelection">${ICON('Trash', 13)}${translate("Excluir tabela")}<span class="mono" style="font-size:10.5px;color:var(--faint);margin-left:4px">Del</span></button></div>`;
}
