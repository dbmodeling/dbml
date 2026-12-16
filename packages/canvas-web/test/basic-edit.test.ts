// @vitest-environment jsdom
/** Edição básica no canvas Web: copiar/colar, menu de contexto, ordem das colunas, setas, alinhar e detalhe. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CANVAS_EDIT, COLUMN_MOVE_ACT } from '../src/constants';
import type { SidecarLayout, WasmApi } from '../src/types';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const SOURCE = `Table users {
  id int [pk]
  email varchar
  bio text
}
Table orders {
  id int [pk]
  user_id int
}
Table items {
  id int [pk]
}
`;

function multiTableWasm() {
  const base = fakeWasm();
  let detail: { default?: string; tables?: Record<string, string> } = {};
  const tables = () => [
    {
      name: 'users',
      columns: [
        { name: 'id', ty: 'int', pk: true, not_null: true, unique: false },
        { name: 'email', ty: 'varchar', pk: false, not_null: false, unique: false },
        { name: 'bio', ty: 'text', pk: false, not_null: false, unique: false, origin: 'audit' },
      ],
    },
    { name: 'orders', columns: [{ name: 'id', ty: 'int', pk: true, not_null: true, unique: false }] },
    { name: 'items', columns: [{ name: 'id', ty: 'int', pk: true, not_null: true, unique: false }] },
  ];
  const positions: Record<string, { x: number; y: number }> = {
    users: { x: 0, y: 0 },
    orders: { x: 300, y: 40 },
    items: { x: 600, y: 80 },
  };
  const apply_command = vi.fn((src: string, cmd: { action: string; payload?: Record<string, unknown> }) => {
    if (cmd.action === 'paste_tables' && String(cmd.payload?.dbml ?? '').trim() === 'nada') {
      throw new Error('no tables');
    }
    return {
      range: { start: { line: 0, character: 0 }, end: { line: 0, character: 0 } },
      byte_start: 0,
      byte_end: 0,
      new_text: '',
      updated_source: src,
      created_tables: cmd.action === 'duplicate_tables' ? [['users', 'users_copy']] : undefined,
    };
  });
  const copy_tables = vi.fn((_src: string, names: string[]) => (names.length ? `Table ${names[0]} { id int }` : undefined));
  const arrange_cards = vi.fn((cards: Array<{ x: number; y: number }>, how: string) => {
    if (how === 'left') {
      const minX = Math.min(...cards.map((c) => c.x));
      return cards.map((c) => ({ x: minX, y: c.y }));
    }
    return cards.map((c, i) => ({ x: i * 250, y: c.y }));
  });
  const copy_offset = vi.fn(() => 32);

  class FakeSession {
    analyze() {
      return { schema: { tables: tables(), refs: [], groups: [] }, diagnostics: [], enums: [] };
    }
    set_detail(config: { default?: string; tables?: Record<string, string> }) {
      detail = { default: config.default, tables: { ...(config.tables ?? {}) } };
    }
    compute_scene(_src: string, known: Record<string, { x: number; y: number }>) {
      const pos = { ...positions, ...known };
      return {
        positions: pos,
        tables: tables().map((t) => {
          const lvl = detail.tables?.[t.name] ?? detail.default ?? 'full';
          const hidden =
            lvl === 'collapsed'
              ? t.columns.map((c) => c.name)
              : lvl === 'keys_only'
                ? t.columns.filter((c) => !c.pk).map((c) => c.name)
                : [];
          const vis = t.columns.length - hidden.length;
          return {
            name: t.name,
            x: pos[t.name].x,
            y: pos[t.name].y,
            w: 220,
            h: 40 + vis * 24,
            tint: null,
            fk_columns: [],
            hidden_columns: hidden.length ? hidden : undefined,
          };
        }),
        groups: [],
        edges: [],
      };
    }
    route_edges() {
      return [];
    }
    free() {}
  }

  return {
    wasm: {
      ...base,
      parse_and_analyze: () => ({ schema: { tables: tables(), refs: [], groups: [] }, diagnostics: [], enums: [] }),
      compute_scene: (src: string, known: Record<string, { x: number; y: number }>) => new FakeSession().compute_scene(src, known),
      apply_command,
      copy_tables,
      arrange_cards,
      copy_offset,
      Session: FakeSession,
    } as unknown as WasmApi,
    apply_command,
    copy_tables,
    arrange_cards,
  };
}

function setup(layout?: SidecarLayout) {
  const saved: SidecarLayout[] = [];
  const transport = Object.assign(fakeTransport(), {
    saveLayout: async (l: SidecarLayout) => {
      saved.push(l);
    },
  });
  const { wasm, apply_command, copy_tables, arrange_cards } = multiTableWasm();
  const mounted = mount(transport, wasm);
  transport.update(SOURCE, layout, { saved: true, documentId: '/ws/schema.dbml' });
  frame();
  return { ...mounted, transport, saved, apply_command, copy_tables, arrange_cards, parts: partsOf(mounted.workbench) };
}

beforeEach(() => {
  installDomStubs();
  document.body.innerHTML = '';
  localStorage.setItem('dbmodeling.prefs', JSON.stringify({ lang: 'pt-BR' }));
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('Edição básica no canvas Web', () => {
  it('Ctrl+A seleciona todas as tabelas e Ctrl+D duplica', () => {
    const { parts, apply_command } = setup();
    parts.edit.selectAll();
    expect(parts.state.selection).toEqual(['users', 'orders', 'items']);
    parts.edit.duplicate();
    expect(apply_command).toHaveBeenCalledWith(
      SOURCE,
      expect.objectContaining({ action: 'duplicate_tables', payload: { names: ['users', 'orders', 'items'] } }),
    );
  });

  it('setas movem tabelas selecionadas (8 e Shift=1) e Desfazer reverte', () => {
    const { parts } = setup();
    parts.state.selection = ['users'];
    const before = { ...parts.state.positions.users };
    parts.edit.moveSelection(CANVAS_EDIT.NUDGE_STEP, 0);
    expect(parts.state.positions.users).toEqual({ x: before.x + CANVAS_EDIT.NUDGE_STEP, y: before.y });
    parts.edit.moveSelection(0, CANVAS_EDIT.NUDGE_FINE);
    expect(parts.state.positions.users).toEqual({ x: before.x + CANVAS_EDIT.NUDGE_STEP, y: before.y + CANVAS_EDIT.NUDGE_FINE });
    parts.history.undo();
    expect(parts.state.positions.users).toEqual({ x: before.x + CANVAS_EDIT.NUDGE_STEP, y: before.y });
  });

  it('alinhar à esquerda e distribuir exigem mínimo de tabelas e entram no desfazer', () => {
    const { parts, arrange_cards } = setup();
    parts.state.selection = ['users'];
    parts.edit.arrange('left');
    expect(arrange_cards).not.toHaveBeenCalled();

    parts.state.selection = ['users', 'orders'];
    parts.edit.arrange('left');
    expect(arrange_cards).toHaveBeenCalledTimes(1);
    expect(parts.state.positions.orders.x).toBe(0);
    parts.history.undo();
    expect(parts.state.positions.orders.x).toBe(300);
  });

  it('menu do botão direito abre para tabela e fundo e navega com teclado', () => {
    const { root, parts } = setup();
    parts.state.selection = ['users'];
    parts.contextMenu.openAtSelection();
    const menu = root.querySelector('.menu.ctx') as HTMLElement | null;
    expect(menu).not.toBeNull();
    expect(menu!.querySelector('[data-act="CopyTables"]')).not.toBeNull();
    expect(menu!.querySelector('[data-act="CycleCardDetail"]')).not.toBeNull();

    menu!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(root.querySelector('.menu.ctx')).toBeNull();
  });

  it('botões de ordem das colunas no inspector desabilitam nas pontas e em colunas de TablePartial', () => {
    const { root, parts } = setup();
    parts.state.selection = ['users'];
    parts.inspector.renderInspector();
    const btns = (col: string) =>
      Array.from(root.querySelectorAll<HTMLButtonElement>(`[data-act="${COLUMN_MOVE_ACT}"][data-col="${col}"]`));
    const [idUp, idDown] = btns('id');
    const [emailUp, emailDown] = btns('email');
    const [bioUp, bioDown] = btns('bio');
    expect(idUp.disabled).toBe(true);
    expect(idDown.disabled).toBe(false);
    expect(emailUp.disabled).toBe(false);
    // `email` faz fronteira com `bio` (herdada de TablePartial): não pode descer sobre ela
    expect(emailDown.disabled).toBe(true);
    // `bio` vem de TablePartial (`origin: 'audit'`)
    expect(bioUp.disabled).toBe(true);
    expect(bioDown.disabled).toBe(true);
  });

  it('alternar detalhe do cartão alterna full -> keys_only -> collapsed -> full e grava no sidecar', () => {
    const { parts } = setup({ positions: { users: { x: 0, y: 0 } }, detail: { users: 'invalid' } as never });
    // valor inválido é ignorado
    expect(parts.doc.detailLevels()).toEqual({ default: 'full', tables: {} });
    parts.state.selection = ['users'];
    parts.edit.cycleDetail(false);
    expect(parts.doc.detailLevels()).toEqual({ default: 'full', tables: { users: 'keys_only' } });
    expect(parts.state.extraLayout.detail).toEqual({ tables: { users: 'keys_only' } });
    parts.edit.cycleDetail(false);
    expect(parts.doc.detailLevels()).toEqual({ default: 'full', tables: { users: 'collapsed' } });
    parts.edit.cycleDetail(false);
    expect(parts.doc.detailLevels()).toEqual({ default: 'full', tables: {} });
    expect(parts.state.extraLayout).not.toHaveProperty('detail');

    // alternar padrão do diagrama (`all = true`)
    parts.edit.cycleDetail(true);
    expect(parts.doc.detailLevels()).toEqual({ default: 'keys_only', tables: {} });
    expect(parts.state.extraLayout.detail).toEqual({ default: 'keys_only' });
  });

  it('ToggleGridSnap alterna o snap à grade e atualiza o botão na barra de status', () => {
    const { root, parts } = setup();
    expect(parts.state.gridSnap).toBe(false);
    parts.actions.runAction('ToggleGridSnap');
    expect(parts.state.gridSnap).toBe(true);
    parts.chrome.renderStatus();
    const btn = root.querySelector('[data-act="ToggleGridSnap"]');
    expect(btn?.getAttribute('aria-pressed')).toBe('true');
    parts.actions.runAction('ToggleGridSnap');
    expect(parts.state.gridSnap).toBe(false);
  });

  it('ajuda de atalhos inclui as dicas das setas', () => {
    const { root, parts } = setup();
    parts.overlays.openShortcuts();
    const body = root.querySelector('#sc-body')?.textContent ?? '';
    expect(body).toContain('Mover tabelas selecionadas (8)');
    expect(body).toContain('Mover tabelas selecionadas (1)');
  });
});
