/**
 * Renderização e interações do painel Conexões na sidebar esquerda (tickets 08, 14, 20).
 */

import {
  CONNECTIONS_LIMITS,
  CONNECTIONS_UI,
  DIALECT_SHORT_BADGE,
} from '../constants';
import { t } from '../i18n';
import { formatShortcutLabel, isMacPlatform } from '../platform';
import {
  formatConnectionTarget,
  needsWeakTlsWarning,
  searchSavedConnections,
  sortedSavedConnectionsView,
} from '../saved-model';
import type { ConnectionGroup, ConnectionId, GroupId, SavedConnection } from '../saved-types';
import { WorkbenchPart } from './part';
import { esc, ICON } from './shared';

const KEY = {
  UP: 'ArrowUp',
  DOWN: 'ArrowDown',
  LEFT: 'ArrowLeft',
  RIGHT: 'ArrowRight',
  HOME: 'Home',
  END: 'End',
  ENTER: 'Enter',
  ESCAPE: 'Escape',
  F2: 'F2',
  DELETE: 'Delete',
  BACKSPACE: 'Backspace',
  F10: 'F10',
  CONTEXT_MENU: 'ContextMenu',
} as const;

/** Escapa HTML e envolve ocorrências da busca em `<mark class="conn-hl">`. */
function highlightEscaped(text: string, query: string): string {
  const needle = query.trim();
  if (!needle) return esc(text);
  const lowerText = text.toLowerCase();
  const lowerNeedle = needle.toLowerCase();
  let out = '';
  let pos = 0;
  while (pos < text.length) {
    const idx = lowerText.indexOf(lowerNeedle, pos);
    if (idx < 0) {
      out += esc(text.slice(pos));
      break;
    }
    if (idx > pos) out += esc(text.slice(pos, idx));
    out += `<mark class="conn-hl">${esc(text.slice(idx, idx + needle.length))}</mark>`;
    pos = idx + needle.length;
  }
  return out;
}

export class ConnectionsPanelView extends WorkbenchPart {
  private typeAheadBuffer = '';
  private typeAheadTimer: number | undefined;

  renderHtml(): string {
    const query = this.s.connectionsSearch;
    const searching = query.trim().length > 0;
    const filterBar = this.s.connectionsSearchOpen
      ? `<div class="conn-search-wrap">
           <input class="fld" id="${CONNECTIONS_UI.SEARCH_INPUT_ID}" type="text" placeholder="${esc(t('Buscar conexões'))}" aria-label="${esc(t('Buscar conexões'))}" value="${esc(query)}" autocomplete="off" spellcheck="false">
           ${query ? `<button type="button" class="ib sm" data-act="${CONNECTIONS_UI.ACT_SEARCH_CLEAR}" title="${esc(t('Limpar busca'))}" aria-label="${esc(t('Limpar busca'))}">${ICON('X', 12)}</button>` : ''}
         </div>`
      : '';

    const newGroupBar = this.s.connectionsNewGroupOpen
      ? `<div class="conn-new-grp">
           <input class="fld" id="${CONNECTIONS_UI.NEW_GROUP_INPUT_ID}" type="text" placeholder="${esc(t('Nome do grupo'))}" aria-label="${esc(t('Nome do grupo'))}" autocomplete="off" spellcheck="false">
         </div>`
      : '';

    const header = `<div class="phead">${esc(t('Conexões'))}<span class="grow"></span>
      <button type="button" class="ib sm ${this.s.connectionsSearchOpen ? 'on' : ''}" data-act="${CONNECTIONS_UI.ACT_SEARCH_TOGGLE}" title="${esc(`${t('Buscar conexões')} · ${formatShortcutLabel('Ctrl+F')}`)}" aria-label="${esc(t('Buscar conexões'))}">${ICON('Search', 14)}</button>
      <button type="button" class="ib sm" data-act="${CONNECTIONS_UI.ACT_NEW_GROUP}" title="${esc(t('Novo grupo…'))}" aria-label="${esc(t('Novo grupo…'))}">${ICON('FolderPlus', 14)}</button>
      <button type="button" class="ib sm" data-act="${CONNECTIONS_UI.ACT_NEW_CONN}" title="${esc(t('Nova conexão'))}" aria-label="${esc(t('Nova conexão'))}">${ICON('Plus', 14)}</button>
      <button type="button" class="ib sm" data-act="ToggleSidebar" title="${esc(formatShortcutLabel(t('Fechar painel · Ctrl+B')))}" aria-label="${esc(t('Fechar painel · Ctrl+B'))}">${ICON('ChevronsLeft', 14)}</button></div>`;

    let body = '';
    if (this.s.connectionsError) {
      body = `<div class="conn-error" role="alert">
        <div class="conn-error-hd">${ICON('TriangleAlert', 15)}<span>${esc(t('Não foi possível ler connections.json'))}</span></div>
        <div class="conn-error-msg">${esc(this.s.connectionsError.message)}</div>
        <button type="button" class="btn sm" data-act="${CONNECTIONS_UI.ACT_RETRY_LOAD}">${ICON('RefreshCw', 13)}<span>${esc(t('Tentar novamente'))}</span></button>
      </div>`;
    } else if (
      this.s.connectionsData.connections.length === 0 &&
      this.s.connectionsData.groups.length === 0
    ) {
      body = `<div class="conn-empty">
        <p class="conn-empty-title">${esc(t('Nenhuma conexão salva ainda.'))}</p>
        <button type="button" class="btn sm primary" data-act="${CONNECTIONS_UI.ACT_NEW_CONN}">${ICON('Plus', 13)}<span>${esc(t('Nova conexão'))}</span></button>
        <p class="conn-empty-hint">${esc(t('Dica: use Conectar a… ({})', formatShortcutLabel('Ctrl+K')))}</p>
      </div>`;
    } else {
      body = this.treeHtml(searching, query);
    }

    return `${header}${filterBar}${newGroupBar}<div class="pbody">${body}<div class="grow" style="border-top:1px solid var(--edge-soft)"></div></div>`;
  }

  private treeHtml(searching: boolean, query: string): string {
    const view = sortedSavedConnectionsView(this.s.wasm, this.s.connectionsData);
    const matchingIds = searching
      ? new Set(searchSavedConnections(this.s.wasm, this.s.connectionsData, query).map((c) => c.id))
      : null;

    const visibleKeys: string[] = [];
    if (view.groups.length === 0) {
      for (const c of view.ungrouped) {
        if (!matchingIds || matchingIds.has(c.id)) visibleKeys.push(`conn:${c.id}`);
      }
    } else {
      for (const entry of view.groups) {
        const conns = matchingIds
          ? entry.connections.filter((c) => matchingIds.has(c.id))
          : entry.connections;
        const groupMatchesQuery = searching && entry.group.name.toLowerCase().includes(query.trim().toLowerCase());
        if (searching && conns.length === 0 && !groupMatchesQuery) continue;
        visibleKeys.push(`grp:${entry.group.id}`);
        const expanded = searching ? true : !entry.group.collapsed;
        if (expanded) {
          for (const c of conns) visibleKeys.push(`conn:${c.id}`);
        }
      }
      const ungroupedConns = matchingIds
        ? view.ungrouped.filter((c) => matchingIds.has(c.id))
        : view.ungrouped;
      if (ungroupedConns.length > 0) {
        for (const c of ungroupedConns) visibleKeys.push(`conn:${c.id}`);
      }
    }

    if (searching && visibleKeys.length === 0) {
      return `<div class="pempty">${esc(t('Nenhuma conexão encontrada'))}</div>`;
    }

    const activeKey =
      this.s.connectionsSelectedKey && visibleKeys.includes(this.s.connectionsSelectedKey)
        ? this.s.connectionsSelectedKey
        : visibleKeys[0] ?? null;

    if (view.groups.length === 0) {
      const conns = matchingIds
        ? view.ungrouped.filter((c) => matchingIds.has(c.id))
        : view.ungrouped;
      const rows = conns
        .map((c, idx) =>
          this.connectionRowHtml(c, 1, conns.length, idx + 1, `conn:${c.id}` === activeKey, query, null)
        )
        .join('');
      return `<div class="conn-tree" id="${CONNECTIONS_UI.TREE_ID}" role="tree" aria-label="${esc(t('Conexões'))}">${rows}</div>`;
    }

    const visibleGroups = view.groups.filter((entry) => {
      if (!matchingIds) return true;
      const hasMatch = entry.connections.some((c) => matchingIds.has(c.id));
      const groupNameMatch = entry.group.name.toLowerCase().includes(query.trim().toLowerCase());
      return hasMatch || groupNameMatch;
    });

    const parts: string[] = [];
    visibleGroups.forEach((entry, gIdx) => {
      const { group, connections } = entry;
      const conns = matchingIds ? connections.filter((c) => matchingIds.has(c.id)) : connections;
      const expanded = searching ? true : !group.collapsed;
      const gKey = `grp:${group.id}`;
      const isSelected = gKey === activeKey;
      const editingGroup =
        this.s.connectionsInlineEdit?.kind === 'group' && this.s.connectionsInlineEdit.id === group.id;
      const nameHtml = editingGroup
        ? `<input class="fld bare conn-inline-input" id="${CONNECTIONS_UI.INLINE_INPUT_ID}" type="text" value="${esc(this.s.connectionsInlineEdit!.draft)}" aria-label="${esc(t('Nome do grupo'))}" autocomplete="off" spellcheck="false">`
        : `<span class="nm">${highlightEscaped(group.name, query)}</span>`;

      parts.push(`<div class="conn-grp-drop" ${CONNECTIONS_UI.DATA_GROUP_ID}="${esc(group.id)}">
        <div role="treeitem" class="trow conn-row conn-grp ${isSelected ? 'on' : ''}"
          tabindex="${isSelected ? '0' : '-1'}"
          aria-level="1"
          aria-expanded="${expanded}"
          aria-selected="${isSelected}"
          aria-setsize="${visibleGroups.length}"
          aria-posinset="${gIdx + 1}"
          ${CONNECTIONS_UI.DATA_ITEM_KEY}="${esc(gKey)}"
          ${CONNECTIONS_UI.DATA_GROUP_ID}="${esc(group.id)}">
          <span class="conn-chev" aria-hidden="true">${ICON(expanded ? 'ChevronDown' : 'ChevronRight', 13)}</span>
          <span class="conn-grp-ico" aria-hidden="true">${ICON(expanded ? 'FolderOpen' : 'Folder', 14)}</span>
          ${nameHtml}
          <span class="grow"></span>
          <span class="pill">${conns.length}</span>
          <span class="conn-row-acts">
            <button type="button" class="ib sm" tabindex="-1" data-act="${CONNECTIONS_UI.ACT_MENU}" ${CONNECTIONS_UI.DATA_GROUP_ID}="${esc(group.id)}" aria-label="${esc(t('Ações de {}', group.name))}" title="${esc(t('Mais ações'))}">${ICON('Ellipsis', 13)}</button>
          </span>
        </div>`);

      if (expanded) {
        parts.push(
          conns
            .map((c, cIdx) =>
              this.connectionRowHtml(
                c,
                2,
                conns.length,
                cIdx + 1,
                `conn:${c.id}` === activeKey,
                query,
                group.id
              )
            )
            .join('')
        );
      }
      parts.push('</div>');
    });

    const ungroupedConns = matchingIds
      ? view.ungrouped.filter((c) => matchingIds.has(c.id))
      : view.ungrouped;
    if (ungroupedConns.length > 0) {
      parts.push(`<div class="conn-grp-drop conn-ungrouped-sec" ${CONNECTIONS_UI.DATA_GROUP_ID}="${CONNECTIONS_UI.UNGROUPED_KEY}">
        <div class="pshd conn-ungrouped-hd" aria-hidden="true"><span>${esc(t('Sem grupo'))}</span><span class="pill">${ungroupedConns.length}</span></div>
        ${ungroupedConns
          .map((c, idx) =>
            this.connectionRowHtml(
              c,
              1,
              ungroupedConns.length,
              idx + 1,
              `conn:${c.id}` === activeKey,
              query,
              null
            )
          )
          .join('')}
      </div>`);
    } else if (visibleGroups.length > 0) {
      // Zona de soltura discreta para remover conexão de um grupo por drag-and-drop
      parts.push(`<div class="conn-grp-drop conn-ungrouped-drop" ${CONNECTIONS_UI.DATA_GROUP_ID}="${CONNECTIONS_UI.UNGROUPED_KEY}">${esc(t('Sem grupo'))}</div>`);
    }

    return `<div class="conn-tree" id="${CONNECTIONS_UI.TREE_ID}" role="tree" aria-label="${esc(t('Conexões'))}">${parts.join('')}</div>`;
  }

  private connectionRowHtml(
    conn: SavedConnection,
    level: number,
    setSize: number,
    posInSet: number,
    isSelected: boolean,
    query: string,
    parentGroupId: GroupId | null
  ): string {
    const key = `conn:${conn.id}`;
    const target = formatConnectionTarget(conn);
    const targetId = `${CONNECTIONS_UI.ROW_TARGET_ID_PREFIX}${esc(conn.id)}`;
    const inUse = this.s.docOrigin?.connectionId === conn.id;
    const weakTls = needsWeakTlsWarning(conn);
    const editing =
      this.s.connectionsInlineEdit?.kind === 'connection' &&
      this.s.connectionsInlineEdit.id === conn.id;

    const nameHtml = editing
      ? `<input class="fld bare conn-inline-input" id="${CONNECTIONS_UI.INLINE_INPUT_ID}" type="text" value="${esc(this.s.connectionsInlineEdit!.draft)}" aria-label="${esc(t('Nome'))}" autocomplete="off" spellcheck="false">`
      : `<span class="conn-name">${highlightEscaped(conn.name, query)}</span>`;

    const lockHtml = conn.password_saved
      ? `<span class="conn-lock" title="${esc(t('Senha salva no cofre'))}" aria-label="${esc(t('Senha salva no cofre'))}">${ICON('Lock', 11)}</span>`
      : '';
    const inUseHtml = inUse
      ? `<span class="conn-badge-use">${esc(t('em uso'))}</span>`
      : '';
    const weakTlsHtml = weakTls
      ? `<span class="conn-badge-tls" title="${esc(t('TLS fraco em host remoto (a senha pode viajar sem verificação)'))}" aria-label="${esc(t('TLS fraco em host remoto (a senha pode viajar sem verificação)'))}">${ICON('TriangleAlert', 12)}</span>`
      : '';

    const confirmHtml =
      this.s.connectionsWeakTlsConfirmId === conn.id
        ? `<div class="conn-tls-confirm" role="region" aria-label="${esc(t('TLS fraco em host remoto. Conectar assim mesmo?'))}">
             <div class="conn-tls-msg">${ICON('TriangleAlert', 13)}<span>${esc(t('TLS fraco em host remoto. Conectar assim mesmo?'))}</span></div>
             <div class="conn-tls-actions">
               <button type="button" class="btn sm primary" data-act="${CONNECTIONS_UI.ACT_WEAK_TLS_CONFIRM}" ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(conn.id)}">${esc(t('Conectar assim mesmo'))}</button>
               <button type="button" class="btn sm ghost" data-act="${CONNECTIONS_UI.ACT_WEAK_TLS_CANCEL}" ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(conn.id)}">${esc(t('Cancelar'))}</button>
             </div>
           </div>`
        : '';

    return `<div class="conn-item-wrap">
      <div role="treeitem"
        class="trow conn-row ${level > 1 ? 'sub' : ''} ${isSelected ? 'on' : ''}"
        tabindex="${isSelected ? '0' : '-1'}"
        draggable="true"
        aria-level="${level}"
        aria-selected="${isSelected}"
        aria-setsize="${setSize}"
        aria-posinset="${posInSet}"
        aria-label="${esc(conn.name)}"
        aria-describedby="${targetId}"
        ${CONNECTIONS_UI.DATA_ITEM_KEY}="${esc(key)}"
        ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(conn.id)}"
        ${parentGroupId ? `${CONNECTIONS_UI.DATA_GROUP_ID}="${esc(parentGroupId)}"` : ''}>
        <span class="conn-dialect" data-dialect="${esc(conn.dialect)}" aria-hidden="true">${DIALECT_SHORT_BADGE[conn.dialect]}</span>
        ${nameHtml}
        <span class="conn-target mono" id="${targetId}" title="${esc(target)}">${highlightEscaped(target, query)}</span>
        ${weakTlsHtml}${lockHtml}${inUseHtml}
        <span class="conn-row-acts">
          <button type="button" class="ib sm" tabindex="-1" data-act="${CONNECTIONS_UI.ACT_CONNECT}" ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(conn.id)}" title="${esc(t('Conectar'))}" aria-label="${esc(`${t('Conectar')} ${conn.name}`)}">${ICON('Play', 12)}</button>
          <button type="button" class="ib sm" tabindex="-1" data-act="${CONNECTIONS_UI.ACT_MENU}" ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(conn.id)}" title="${esc(t('Mais ações'))}" aria-label="${esc(t('Ações de {}', conn.name))}">${ICON('Ellipsis', 13)}</button>
        </span>
      </div>
      ${confirmHtml}
    </div>`;
  }

  /** Liga eventos do painel após cada renderização da sidebar. */
  bind(el: HTMLElement): void {
    this.bindSearch(el);
    this.bindNewGroupInput(el);
    this.bindInlineRename(el);
    this.bindTree(el);
    this.bindDragAndDrop(el);
  }

  private bindSearch(el: HTMLElement): void {
    const searchInput = el.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`);
    if (!searchInput) return;
    searchInput.addEventListener('input', () => {
      this.s.connectionsSearch = searchInput.value;
      const pos = searchInput.selectionStart ?? searchInput.value.length;
      this.ctx.sidebar.renderSidebar();
      const next = el.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`);
      next?.focus({ preventScroll: true });
      next?.setSelectionRange(pos, pos);
    });
    searchInput.addEventListener('keydown', (e) => {
      if (e.key === KEY.ESCAPE) {
        e.preventDefault();
        e.stopPropagation();
        if (this.s.connectionsSearch) {
          this.s.connectionsSearch = '';
          this.ctx.sidebar.renderSidebar();
          el.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.SEARCH_INPUT_ID}`)?.focus();
        } else {
          this.s.connectionsSearchOpen = false;
          this.ctx.sidebar.renderSidebar();
          this.focusSelectedTreeItem(el);
        }
      }
    });
  }

  private bindNewGroupInput(el: HTMLElement): void {
    const inp = el.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.NEW_GROUP_INPUT_ID}`);
    if (!inp) return;
    let settled = false;
    const cancel = () => {
      if (settled) return;
      settled = true;
      this.s.connectionsNewGroupOpen = false;
      this.ctx.sidebar.renderSidebar();
      this.focusSelectedTreeItem(el);
    };
    const commit = () => {
      if (settled) return;
      settled = true;
      const name = inp.value.trim();
      this.s.connectionsNewGroupOpen = false;
      this.ctx.sidebar.renderSidebar();
      if (name) {
        void this.ctx.connections.createGroup(name);
      }
      this.focusSelectedTreeItem(el);
    };
    inp.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === KEY.ENTER) {
        e.preventDefault();
        commit();
      } else if (e.key === KEY.ESCAPE) {
        e.preventDefault();
        cancel();
      }
    });
    inp.addEventListener('blur', commit);
    inp.focus();
  }

  private bindInlineRename(el: HTMLElement): void {
    const inp = el.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.INLINE_INPUT_ID}`);
    if (!inp) return;
    let cancelled = false;
    const edit = this.s.connectionsInlineEdit;
    if (!edit) return;

    const finish = (commitChanges: boolean) => {
      if (!this.s.connectionsInlineEdit) return;
      const current = this.s.connectionsInlineEdit;
      const trimmed = inp.value.trim();
      this.s.connectionsInlineEdit = null;
      this.ctx.sidebar.renderSidebar();
      if (commitChanges && trimmed && trimmed !== current.original) {
        if (current.kind === 'connection') {
          void this.ctx.connections.renameConnection(current.id, trimmed);
        } else {
          void this.ctx.connections.renameGroup(current.id, trimmed);
        }
      }
      const key = `${current.kind === 'connection' ? 'conn' : 'grp'}:${current.id}`;
      this.s.connectionsSelectedKey = key;
      this.focusTreeItemByKey(el, key);
    };

    inp.addEventListener('input', () => {
      if (this.s.connectionsInlineEdit) {
        this.s.connectionsInlineEdit.draft = inp.value;
      }
    });
    inp.addEventListener('click', (e) => e.stopPropagation());
    inp.addEventListener('dblclick', (e) => e.stopPropagation());
    inp.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === KEY.ENTER) {
        e.preventDefault();
        finish(true);
      } else if (e.key === KEY.ESCAPE) {
        e.preventDefault();
        cancelled = true;
        finish(false);
      }
    });
    inp.addEventListener('blur', () => {
      if (!cancelled) finish(true);
    });
    inp.focus();
    inp.select();
  }

  private bindTree(el: HTMLElement): void {
    const tree = el.querySelector<HTMLElement>(`#${CONNECTIONS_UI.TREE_ID}`);
    if (!tree) return;

    tree.addEventListener('click', (e) => {
      const target = e.target as HTMLElement;
      if (target.closest('[data-act]') || target.tagName === 'INPUT') return;
      const row = target.closest<HTMLElement>('[role="treeitem"]');
      if (!row) return;
      const key = row.getAttribute(CONNECTIONS_UI.DATA_ITEM_KEY);
      if (!key) return;
      this.selectAndFocus(el, key);

      if (e.ctrlKey && isMacPlatform()) {
        e.preventDefault();
        this.openRowContextMenu(row);
        return;
      }

      if (key.startsWith('grp:')) {
        const gid = key.slice(4);
        const grp = this.s.connectionsData.groups.find((g) => g.id === gid);
        if (grp) void this.ctx.connections.setGroupCollapsed(gid, !grp.collapsed);
      }
    });

    tree.addEventListener('dblclick', (e) => {
      const target = e.target as HTMLElement;
      if (target.closest('[data-act]') || target.tagName === 'INPUT') return;
      const row = target.closest<HTMLElement>('[role="treeitem"]');
      const connId = row?.getAttribute(CONNECTIONS_UI.DATA_CONN_ID);
      if (connId) {
        void this.ctx.connections.connectSavedConnection(connId);
      }
    });

    tree.addEventListener('contextmenu', (e) => {
      const row = (e.target as HTMLElement).closest<HTMLElement>('[role="treeitem"]');
      if (!row) return;
      e.preventDefault();
      const key = row.getAttribute(CONNECTIONS_UI.DATA_ITEM_KEY);
      if (key) this.selectAndFocus(el, key);
      this.openRowContextMenu(row, e.clientX, e.clientY);
    });

    tree.addEventListener('keydown', (e) => {
      const target = e.target as HTMLElement;
      if (target.tagName === 'INPUT') return;
      const row = target.closest<HTMLElement>('[role="treeitem"]');
      if (!row) return;
      const items = [...tree.querySelectorAll<HTMLElement>('[role="treeitem"]')];
      const idx = items.indexOf(row);
      if (idx < 0) return;

      const key = row.getAttribute(CONNECTIONS_UI.DATA_ITEM_KEY) ?? '';
      const connId = row.getAttribute(CONNECTIONS_UI.DATA_CONN_ID);
      const groupId = row.getAttribute(CONNECTIONS_UI.DATA_GROUP_ID);

      if (e.key === KEY.DOWN) {
        e.preventDefault();
        const next = items[Math.min(idx + 1, items.length - 1)];
        if (next) this.selectAndFocusElement(tree, next);
      } else if (e.key === KEY.UP) {
        e.preventDefault();
        const prev = items[Math.max(idx - 1, 0)];
        if (prev) this.selectAndFocusElement(tree, prev);
      } else if (e.key === KEY.HOME) {
        e.preventDefault();
        if (items[0]) this.selectAndFocusElement(tree, items[0]);
      } else if (e.key === KEY.END) {
        e.preventDefault();
        if (items.length > 0) this.selectAndFocusElement(tree, items[items.length - 1]);
      } else if (e.key === KEY.RIGHT) {
        e.preventDefault();
        if (key.startsWith('grp:') && groupId) {
          const grp = this.s.connectionsData.groups.find((g) => g.id === groupId);
          if (grp?.collapsed) {
            void this.ctx.connections.setGroupCollapsed(groupId, false);
          } else {
            const firstChild = items[idx + 1];
            if (firstChild && firstChild.getAttribute(CONNECTIONS_UI.DATA_GROUP_ID) === groupId) {
              this.selectAndFocusElement(tree, firstChild);
            }
          }
        }
      } else if (e.key === KEY.LEFT) {
        e.preventDefault();
        if (key.startsWith('grp:') && groupId) {
          const grp = this.s.connectionsData.groups.find((g) => g.id === groupId);
          if (grp && !grp.collapsed) {
            void this.ctx.connections.setGroupCollapsed(groupId, true);
          }
        } else if (connId && groupId) {
          const parent = items.find((it) => it.getAttribute(CONNECTIONS_UI.DATA_ITEM_KEY) === `grp:${groupId}`);
          if (parent) this.selectAndFocusElement(tree, parent);
        }
      } else if (e.key === KEY.ENTER) {
        e.preventDefault();
        if (key.startsWith('grp:') && groupId) {
          const grp = this.s.connectionsData.groups.find((g) => g.id === groupId);
          if (grp) void this.ctx.connections.setGroupCollapsed(groupId, !grp.collapsed);
        } else if (connId) {
          if (isMacPlatform() && !e.metaKey) {
            this.startInlineRename('connection', connId);
          } else {
            void this.ctx.connections.connectSavedConnection(connId);
          }
        }
      } else if (e.key === KEY.F2) {
        e.preventDefault();
        e.stopPropagation();
        if (connId) this.startInlineRename('connection', connId);
        else if (groupId) this.startInlineRename('group', groupId);
      } else if (e.key === KEY.DELETE || e.key === KEY.BACKSPACE) {
        e.preventDefault();
        e.stopPropagation();
        if (connId) void this.ctx.connections.deleteConnection(connId);
        else if (groupId) void this.ctx.connections.deleteGroup(groupId);
      } else if (e.key === KEY.CONTEXT_MENU || (e.shiftKey && e.key === KEY.F10)) {
        e.preventDefault();
        e.stopPropagation();
        this.openRowContextMenu(row);
      } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        this.handleTypeAhead(tree, items, idx, e.key);
      }
    });
  }

  private handleTypeAhead(
    tree: HTMLElement,
    items: HTMLElement[],
    currentIndex: number,
    char: string
  ): void {
    this.typeAheadBuffer += char.toLowerCase();
    window.clearTimeout(this.typeAheadTimer);
    this.typeAheadTimer = window.setTimeout(() => {
      this.typeAheadBuffer = '';
    }, CONNECTIONS_LIMITS.TYPE_AHEAD_RESET_MS);

    const ordered = [...items.slice(currentIndex + 1), ...items.slice(0, currentIndex + 1)];
    const labelOf = (el: HTMLElement): string =>
      (el.getAttribute('aria-label') || el.querySelector('.conn-name, .nm')?.textContent || '').trim().toLowerCase();

    const match =
      ordered.find((el) => labelOf(el).startsWith(this.typeAheadBuffer)) ??
      (this.typeAheadBuffer.length > 1
        ? ordered.find((el) => labelOf(el).startsWith(char.toLowerCase()))
        : undefined);
    if (match) {
      this.selectAndFocusElement(tree, match);
    }
  }

  private bindDragAndDrop(el: HTMLElement): void {
    const tree = el.querySelector<HTMLElement>(`#${CONNECTIONS_UI.TREE_ID}`);
    if (!tree) return;

    tree.addEventListener('dragstart', (e) => {
      const row = (e.target as HTMLElement).closest<HTMLElement>(`[${CONNECTIONS_UI.DATA_CONN_ID}]`);
      const connId = row?.getAttribute(CONNECTIONS_UI.DATA_CONN_ID);
      if (!connId) return;
      this.s.connectionsDraggingId = connId;
      e.dataTransfer?.setData('text/plain', connId);
      if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
    });

    tree.addEventListener('dragend', () => {
      this.s.connectionsDraggingId = null;
      tree.querySelectorAll('.conn-drop-over').forEach((n) => n.classList.remove('conn-drop-over'));
    });

    for (const dropZone of tree.querySelectorAll<HTMLElement>('.conn-grp-drop')) {
      dropZone.addEventListener('dragover', (e) => {
        if (!this.s.connectionsDraggingId) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
        dropZone.classList.add('conn-drop-over');
      });
      dropZone.addEventListener('dragleave', (e) => {
        if (!dropZone.contains(e.relatedTarget as Node | null)) {
          dropZone.classList.remove('conn-drop-over');
        }
      });
      dropZone.addEventListener('drop', (e) => {
        e.preventDefault();
        dropZone.classList.remove('conn-drop-over');
        const connId = this.s.connectionsDraggingId || e.dataTransfer?.getData('text/plain');
        this.s.connectionsDraggingId = null;
        if (!connId) return;
        const targetGroupRaw = dropZone.getAttribute(CONNECTIONS_UI.DATA_GROUP_ID);
        const targetGroup =
          !targetGroupRaw || targetGroupRaw === CONNECTIONS_UI.UNGROUPED_KEY ? null : targetGroupRaw;
        void this.ctx.connections.moveConnectionToGroup(connId, targetGroup);
      });
    }
  }

  private selectAndFocus(el: HTMLElement, key: string): void {
    const tree = el.querySelector<HTMLElement>(`#${CONNECTIONS_UI.TREE_ID}`);
    const target = el.querySelector<HTMLElement>(`[${CONNECTIONS_UI.DATA_ITEM_KEY}="${CSS.escape(key)}"]`);
    if (tree && target) this.selectAndFocusElement(tree, target);
  }

  private selectAndFocusElement(tree: HTMLElement, target: HTMLElement): void {
    const key = target.getAttribute(CONNECTIONS_UI.DATA_ITEM_KEY);
    if (!key) return;
    this.s.connectionsSelectedKey = key;
    for (const item of tree.querySelectorAll<HTMLElement>('[role="treeitem"]')) {
      const active = item === target;
      item.setAttribute('tabindex', active ? '0' : '-1');
      item.setAttribute('aria-selected', String(active));
      item.classList.toggle('on', active);
    }
    target.focus({ preventScroll: true });
  }

  private focusSelectedTreeItem(el: HTMLElement): void {
    const key = this.s.connectionsSelectedKey;
    if (key) this.focusTreeItemByKey(el, key);
    else el.querySelector<HTMLElement>(`#${CONNECTIONS_UI.TREE_ID} [role="treeitem"]`)?.focus({ preventScroll: true });
  }

  private focusTreeItemByKey(el: HTMLElement, key: string): void {
    el.querySelector<HTMLElement>(
      `#${CONNECTIONS_UI.TREE_ID} [${CONNECTIONS_UI.DATA_ITEM_KEY}="${CSS.escape(key)}"]`
    )?.focus({ preventScroll: true });
  }

  startInlineRename(kind: 'connection' | 'group', id: string): void {
    const name =
      kind === 'connection'
        ? this.s.connectionsData.connections.find((c) => c.id === id)?.name
        : this.s.connectionsData.groups.find((g) => g.id === id)?.name;
    if (name === undefined) return;
    this.s.connectionsInlineEdit = { kind, id, draft: name, original: name };
    this.ctx.sidebar.renderSidebar();
  }

  openRowContextMenu(anchor: HTMLElement, x?: number, y?: number): void {
    const connId = anchor.getAttribute(CONNECTIONS_UI.DATA_CONN_ID);
    const groupId = anchor.getAttribute(CONNECTIONS_UI.DATA_GROUP_ID);
    if (connId) {
      this.openConnectionMenu(anchor, connId, x, y);
    } else if (groupId) {
      this.openGroupMenu(anchor, groupId, x, y);
    }
  }

  openConnectionMenu(anchor: HTMLElement, connId: ConnectionId, x?: number, y?: number): void {
    const item = (act: string, icon: Parameters<typeof ICON>[0], label: string, kbd = '') =>
      `<button type="button" class="mi" role="menuitem" data-act="${act}" ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(connId)}">${ICON(icon, 14)}<span>${esc(label)}</span>${kbd ? `<span class="k">${esc(kbd)}</span>` : ''}</button>`;
    const html = [
      item(CONNECTIONS_UI.ACT_CONNECT, 'Play', t('Conectar'), 'Enter'),
      item(CONNECTIONS_UI.ACT_EDIT, 'Pencil', t('Editar')),
      item(CONNECTIONS_UI.ACT_RENAME, 'Pencil', t('Renomear'), 'F2'),
      item(CONNECTIONS_UI.ACT_MOVE_TO_GROUP, 'Folder', t('Mover para grupo…')),
      item(CONNECTIONS_UI.ACT_DUPLICATE, 'Copy', t('Duplicar')),
      item(CONNECTIONS_UI.ACT_COPY_MASKED, 'Link', t('Copiar string mascarada')),
      '<hr role="separator">',
      item(CONNECTIONS_UI.ACT_DELETE, 'Trash', t('Apagar'), 'Del'),
    ].join('');
    this.openPositionedMenu(anchor, html, 220, x, y);
  }

  openGroupMenu(anchor: HTMLElement, groupId: GroupId, x?: number, y?: number): void {
    const item = (act: string, icon: Parameters<typeof ICON>[0], label: string, kbd = '') =>
      `<button type="button" class="mi" role="menuitem" data-act="${act}" ${CONNECTIONS_UI.DATA_GROUP_ID}="${esc(groupId)}">${ICON(icon, 14)}<span>${esc(label)}</span>${kbd ? `<span class="k">${esc(kbd)}</span>` : ''}</button>`;
    const html = [
      item(CONNECTIONS_UI.ACT_GROUP_RENAME, 'Pencil', t('Renomear grupo'), 'F2'),
      `<button type="button" class="mi" role="menuitem" data-act="${CONNECTIONS_UI.ACT_NEW_GROUP}">${ICON('FolderPlus', 14)}<span>${esc(t('Novo grupo…'))}</span></button>`,
      '<hr role="separator">',
      item(CONNECTIONS_UI.ACT_GROUP_DELETE, 'Trash', t('Apagar grupo'), 'Del'),
    ].join('');
    this.openPositionedMenu(anchor, html, 200, x, y);
  }

  /** Abre lista filtrável "Mover para grupo…" com opção de criar grupo novo na hora. */
  openMoveToGroupMenu(connId: ConnectionId, anchor?: HTMLElement): void {
    const conn = this.s.connectionsData.connections.find((c) => c.id === connId);
    if (!conn) return;
    const hostAnchor =
      anchor ??
      this.s.els['sidebar'].querySelector<HTMLElement>(
        `[${CONNECTIONS_UI.DATA_CONN_ID}="${CSS.escape(connId)}"]`
      ) ??
      this.s.els['sidebar'];

    this.ctx.overlays.closeMenus(true);
    const menu = document.createElement('div');
    menu.className = 'menu conn-move-menu';
    menu.style.width = '230px';
    menu.innerHTML = `
      <div style="padding:4px 4px 6px"><input class="fld" id="${CONNECTIONS_UI.MOVE_SEARCH_ID}" type="text" placeholder="${esc(t('Filtrar grupos…'))}" aria-label="${esc(t('Filtrar grupos…'))}" autocomplete="off" spellcheck="false"></div>
      <div id="conn-move-list"></div>`;
    this.s.wb.appendChild(menu);

    const rect = hostAnchor.getBoundingClientRect();
    menu.style.top = `${Math.min(rect.bottom + 4, window.innerHeight - 240)}px`;
    menu.style.left = `${Math.max(8, Math.min(rect.left, window.innerWidth - 240))}px`;

    const input = menu.querySelector<HTMLInputElement>(`#${CONNECTIONS_UI.MOVE_SEARCH_ID}`)!;
    const listEl = menu.querySelector<HTMLElement>('#conn-move-list')!;

    const draw = () => {
      const q = input.value.trim().toLowerCase();
      const groups: ConnectionGroup[] = [...this.s.connectionsData.groups]
        .filter((g) => !q || g.name.toLowerCase().includes(q))
        .sort((a, b) => a.name.localeCompare(b.name));
      const rows = groups.map(
        (g) => `<button type="button" class="mi ${conn.group === g.id ? 'on' : ''}" data-act="${CONNECTIONS_UI.ACT_ASSIGN_GROUP}" ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(connId)}" ${CONNECTIONS_UI.DATA_GROUP_ID}="${esc(g.id)}">${ICON('Folder', 14)}<span>${esc(g.name)}</span></button>`
      );
      if (conn.group !== null && (!q || t('Sem grupo').toLowerCase().includes(q))) {
        rows.push(
          `<button type="button" class="mi" data-act="${CONNECTIONS_UI.ACT_ASSIGN_GROUP}" ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(connId)}" ${CONNECTIONS_UI.DATA_GROUP_ID}="${CONNECTIONS_UI.UNGROUPED_KEY}">${ICON('X', 14)}<span>${esc(t('Sem grupo'))}</span></button>`
        );
      }
      const newLabel = input.value.trim()
        ? `${t('Novo grupo…')} "${input.value.trim()}"`
        : t('Novo grupo…');
      rows.push(
        `<hr><button type="button" class="mi" data-act="${CONNECTIONS_UI.ACT_CREATE_AND_MOVE_GROUP}" ${CONNECTIONS_UI.DATA_CONN_ID}="${esc(connId)}" data-group-name="${esc(input.value.trim())}">${ICON('FolderPlus', 14)}<span>${esc(newLabel)}</span></button>`
      );
      listEl.innerHTML = rows.join('');
    };
    draw();
    input.addEventListener('input', draw);
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === KEY.ESCAPE) {
        this.ctx.overlays.closeMenus(true);
      }
    });
    input.focus();
  }

  private openPositionedMenu(
    anchor: HTMLElement,
    html: string,
    width: number,
    x?: number,
    y?: number
  ): void {
    this.ctx.overlays.closeMenus(true);
    const menu = document.createElement('div');
    menu.className = 'menu ctx';
    menu.setAttribute('role', 'menu');
    menu.style.width = `${width}px`;
    menu.innerHTML = html;
    this.s.wb.appendChild(menu);
    const rect = anchor.getBoundingClientRect();
    const px = x ?? rect.right - width;
    const py = y ?? rect.bottom + 4;
    menu.style.left = `${Math.max(8, Math.min(px, window.innerWidth - menu.offsetWidth - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(py, window.innerHeight - menu.offsetHeight - 8))}px`;
    menu.addEventListener('keydown', (e) => {
      const items = [...menu.querySelectorAll<HTMLElement>('.mi')];
      const at = items.indexOf(document.activeElement as HTMLElement);
      if (e.key === KEY.DOWN) {
        e.preventDefault();
        items[(at + 1) % items.length]?.focus();
      } else if (e.key === KEY.UP) {
        e.preventDefault();
        items[(at - 1 + items.length) % items.length]?.focus();
      } else if (e.key === KEY.ESCAPE) {
        e.preventDefault();
        e.stopPropagation();
        this.ctx.overlays.closeMenus(true);
        anchor.focus();
      }
    });
    menu.querySelector<HTMLElement>('.mi')?.focus();
  }
}
