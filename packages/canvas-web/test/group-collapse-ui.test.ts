// @vitest-environment jsdom
/** Grupos recolhidos no canvas Web (#196): bloco, ligações agrupadas, ações, seleção, undo e integrações. */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import * as wasmModule from '../src/wasm/dbml_wasm.js';
import { catalog } from '../src/actions';
import { GROUP_COLLAPSE_UI } from '../src/constants';
import { blockInFocus, grownCollapsedGroups, renamedGroupPair, selectionGroups, swapHiddenSelection } from '../src/group-collapse';
import type { Schema, SceneGeometry, SidecarLayout, WasmApi } from '../src/types';
import { fakeTransport, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const SOURCE = `Table users { id int [pk] }
Table a {
  id int [pk]
  u int [ref: > users.id]
  v int [ref: > users.id]
}
Table b {
  id int [pk]
  u int [ref: > users.id]
  a int [ref: > a.id]
}
TableGroup core {
  a
  b
}
`;

const POSITIONS = { users: { x: 824, y: 32 }, a: { x: 32, y: 32 }, b: { x: 396, y: 32 } };

const WASM_LOCAL_PATH = '../src/wasm/dbml_wasm_bg.wasm';
const CLI_ASSETS_DIR = '../../../crates/cli/web/assets';
const WASM_ASSET_PREFIX = 'dbml_wasm_bg-';
const WASM_ASSET_SUFFIX = '.wasm';

const wasm = wasmModule as unknown as WasmApi & { initSync(o: { module: BufferSource }): void };

function readWasmBytes(): Buffer {
  const localPath = resolve(__dirname, WASM_LOCAL_PATH);
  if (existsSync(localPath)) return readFileSync(localPath);
  const assetsDir = resolve(__dirname, CLI_ASSETS_DIR);
  const asset = readdirSync(assetsDir).find(
    (name) => name.startsWith(WASM_ASSET_PREFIX) && name.endsWith(WASM_ASSET_SUFFIX),
  );
  if (!asset) throw new Error(`dbml_wasm_bg.wasm not found in ${localPath} or ${assetsDir}`);
  return readFileSync(resolve(assetsDir, asset));
}

beforeAll(() => {
  wasm.initSync({ module: readWasmBytes() });
});

function setup(layout: Partial<SidecarLayout> = {}) {
  const saved: SidecarLayout[] = [];
  const transport = Object.assign(fakeTransport(), {
    saveLayout: async (l: SidecarLayout) => {
      saved.push(l);
    },
  });
  const mounted = mount(transport, wasm);
  transport.update(SOURCE, { tables: structuredClone(POSITIONS), ...layout } as SidecarLayout, {
    saved: true,
    documentId: '/ws/schema.dbml',
  });
  const parts = partsOf(mounted.workbench);
  const world = () => parts.state.els['world'];
  const render = () => parts.world.renderWorld();
  return { ...mounted, transport, saved, parts, world, render };
}

beforeEach(() => {
  installDomStubs();
  document.body.innerHTML = '';
  localStorage.setItem('dbmodeling.prefs', JSON.stringify({ lang: 'pt-BR' }));
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('regras puras', () => {
  const scene = {
    tables: [
      { name: 'a', collapsed_in: 'core' },
      { name: 'b', collapsed_in: 'core' },
      { name: 'users', collapsed_in: null },
    ],
    blocks: [{ group: 'core', tables: ['a', 'b'] }],
  } as unknown as SceneGeometry;
  const schema = {
    tables: [{ name: 'a' }, { name: 'b' }, { name: 'users' }],
    refs: [],
    groups: [{ name: 'core', tables: ['a', 'b'] }, { name: 'pay', tables: ['users'] }],
  } as unknown as Schema;

  it('tabela escondida na seleção dá lugar ao bloco; bloco expandido sai', () => {
    expect(swapHiddenSelection(['a', 'users', 'b'], ['velho'], scene)).toEqual({ selection: ['users'], blocks: ['core'] });
  });

  it('grupos da seleção vêm das tabelas e dos blocos, sem repetir', () => {
    expect(selectionGroups(['users'], ['core'], schema)).toEqual(['pay', 'core']);
    expect(selectionGroups(['a', 'b'], ['core'], schema)).toEqual(['core']);
  });

  it('grupo recolhido que ganha tabela existente expande; grupo novo e tabela inexistente não contam', () => {
    const next = { ...schema, groups: [{ name: 'core', tables: ['a', 'b', 'users'] }, { name: 'novo', tables: ['x'] }] } as Schema;
    expect(grownCollapsedGroups(schema, next, new Set(['core', 'novo']))).toEqual(['core']);
    expect(grownCollapsedGroups(schema, schema, new Set(['core']))).toEqual([]);
    const ghost = { ...schema, groups: [{ name: 'core', tables: ['a', 'b', 'fantasma'] }, { name: 'pay', tables: ['users'] }] } as Schema;
    expect(grownCollapsedGroups(schema, ghost, new Set(['core']))).toEqual([]);
    const materialized = {
      ...ghost,
      tables: [...schema.tables, { name: 'fantasma' }],
    } as unknown as Schema;
    expect(grownCollapsedGroups(ghost, materialized, new Set(['core']))).toEqual(['core']);
  });

  it('renamedGroupPair detecta troca única de nome de grupo', () => {
    const renamed = { ...schema, groups: [{ name: 'billing', tables: ['a', 'b'] }, { name: 'pay', tables: ['users'] }] } as Schema;
    expect(renamedGroupPair(schema, renamed)).toEqual(['core', 'billing']);
    expect(renamedGroupPair(schema, schema)).toBeNull();
    const added = { ...schema, groups: [...schema.groups, { name: 'extra', tables: ['users'] }] } as Schema;
    expect(renamedGroupPair(schema, added)).toBeNull();
  });

  it('Foco: o bloco é vizinho se alguma tabela for', () => {
    expect(blockInFocus(scene, 'core', new Set(['users', 'b']))).toBe(true);
    expect(blockInFocus(scene, 'core', new Set(['users']))).toBe(false);
  });
});

describe('catálogo', () => {
  it('três ações na paleta, Shift+K só para recolher/expandir', () => {
    const entries = catalog();
    const ids = ['ToggleGroupCollapse', 'CollapseAllGroups', 'ExpandAllGroups'];
    for (const id of ids) expect(entries.some((e) => e.id === id)).toBe(true);
    const shiftK = entries.filter((e) => e.key === 'shift-k');
    expect(shiftK.map((e) => e.id)).toEqual(['ToggleGroupCollapse']);
    expect(shiftK[0].context).toBe('Canvas');
    expect(entries.find((e) => e.id === 'ToggleGroupCollapse')?.label).toBe(GROUP_COLLAPSE_UI.LABEL_TOGGLE);
  });
});

describe('canvas com grupo recolhido', () => {
  it('Shift+K recolhe: tabelas somem, bloco aparece com nome, cor e contagem; texto intacto', async () => {
    const { parts, world, render, transport, saved } = setup();
    parts.state.selection = ['a'];
    parts.actions.runAction('ToggleGroupCollapse');
    render();
    const block = world().querySelector<HTMLElement>('.gblock[data-block="core"]');
    expect(block).not.toBeNull();
    expect(block!.textContent).toContain('core');
    expect(block!.textContent).toContain('2 tabelas');
    expect(block!.getAttribute('aria-label')).toContain('core');
    expect(world().querySelector('.card[data-table="a"]')).toBeNull();
    expect(world().querySelector('.card[data-table="b"]')).toBeNull();
    expect(world().querySelector('.card[data-table="users"]')).not.toBeNull();
    // a seleção troca a tabela pelo bloco
    expect(parts.state.selection).toEqual([]);
    expect(parts.state.selectedBlocks).toEqual(['core']);
    // recolher não move nenhuma tabela (D8)
    expect(parts.state.positions.a).toEqual(POSITIONS.a);
    await parts.doc.saveLayout();
    expect(saved.at(-1)?.groups).toEqual({ core: { collapsed: true } });
    expect(parts.state.source).toBe(SOURCE);
    expect(transport.patches).toEqual([]);
  });

  it('relações do grupo para users viram uma linha com contador; a interna some', () => {
    const { world, render } = setup({ groups: { core: { collapsed: true } } });
    render();
    const counters = [...world().querySelectorAll('.glink-count')].map((n) => n.textContent);
    expect(counters).toEqual(['3']);
    expect(world().querySelectorAll('path.edge').length).toBe(0);
  });

  it('cada acionamento é um passo de desfazer, inclusive "todos"', () => {
    const { parts } = setup();
    parts.actions.runAction('CollapseAllGroups');
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
    parts.actions.runAction('ExpandAllGroups');
    expect(parts.doc.collapsedGroups()).toEqual(new Set());
    parts.history.undo();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
    expect(parts.state.scene?.blocks?.length).toBe(1);
    parts.history.undo();
    expect(parts.doc.collapsedGroups()).toEqual(new Set());
    expect(parts.state.scene?.blocks ?? []).toEqual([]);
    parts.history.redo();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
  });

  it('botão da etiqueta recolhe e botão do bloco expande', () => {
    const { parts, world, render } = setup();
    render();
    world().querySelector<HTMLElement>('.gl [data-act="group-toggle"][data-group="core"]')!.click();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
    render();
    world().querySelector<HTMLElement>('.gblock [data-act="group-toggle"][data-group="core"]')!.click();
    expect(parts.doc.collapsedGroups()).toEqual(new Set());
  });

  it('Enter no bloco focado e duplo clique expandem', () => {
    const { parts, world, render } = setup({ groups: { core: { collapsed: true } } });
    render();
    const block = world().querySelector<HTMLElement>('.gblock')!;
    block.focus();
    block.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(parts.doc.collapsedGroups()).toEqual(new Set());

    parts.groups.toggleGroup('core');
    render();
    const again = world().querySelector<HTMLElement>('.gblock')!;
    again.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, detail: 2 }));
    expect(parts.doc.collapsedGroups()).toEqual(new Set());
  });

  it('arrastar o bloco 200 px move as tabelas escondidas; um passo de desfazer', () => {
    const { parts, world, render } = setup({ groups: { core: { collapsed: true } } });
    render();
    const block = world().querySelector<HTMLElement>('.gblock')!;
    block.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, detail: 1, clientX: 100, clientY: 100 }));
    window.dispatchEvent(new MouseEvent('mousemove', { clientX: 300, clientY: 100 }));
    window.dispatchEvent(new MouseEvent('mouseup'));
    expect(parts.state.positions.a).toEqual({ x: 232, y: 32 });
    expect(parts.state.positions.b).toEqual({ x: 596, y: 32 });
    expect(parts.state.positions.users).toEqual(POSITIONS.users);
    expect(parts.state.scene?.blocks?.[0].x).toBe(232);
    parts.history.undo();
    expect(parts.state.positions.a).toEqual(POSITIONS.a);
    parts.groups.toggleGroup('core');
    expect(parts.state.positions.a).toEqual(POSITIONS.a);
  });

  it('Excluir e Copiar nunca alcançam tabela escondida; Ctrl+A pega o bloco', () => {
    const { parts } = setup({ groups: { core: { collapsed: true } } });
    const dispatch = vi.spyOn(parts.doc, 'dispatch');
    parts.edit.selectAll();
    expect(parts.state.selection).toEqual(['users']);
    expect(parts.state.selectedBlocks).toEqual(['core']);
    parts.state.selection = [];
    parts.actions.runAction('DeleteSelection');
    expect(dispatch).not.toHaveBeenCalled();
    // seleção forjada com tabela escondida é saneada na próxima cena
    parts.state.selection = ['a', 'users'];
    parts.doc.computeScene();
    expect(parts.state.selection).toEqual(['users']);
  });

  it('seleção por retângulo pega o bloco e não as tabelas escondidas', () => {
    const { parts } = setup({ groups: { core: { collapsed: true } } });
    parts.state.drag = { kind: 'marquee', start: { x: 0, y: 0 }, now: { x: 100, y: 100 }, base: [] };
    parts.canvas.onUp();
    expect(parts.state.selection).toEqual([]);
    expect(parts.state.selectedBlocks).toEqual(['core']);
  });

  it('navegar até tabela escondida expande o grupo antes', () => {
    const { parts } = setup({ groups: { core: { collapsed: true } } });
    parts.canvas.focusTable('b');
    expect(parts.doc.collapsedGroups()).toEqual(new Set());
    expect(parts.state.selection).toEqual(['b']);
    parts.history.undo();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
  });

  it('tabela criada no grupo recolhido expande o grupo', () => {
    const { parts } = setup({ groups: { core: { collapsed: true } } });
    parts.history.pushHistory();
    parts.doc.applyPatch(parts.doc.fullReplace(SOURCE.replace('  b\n}', '  b\n  c\n}') + 'Table c { id int }\n'));
    expect(parts.doc.collapsedGroups()).toEqual(new Set());
    parts.history.undo();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
  });

  it('soltar relação no bloco é recusado com dica', () => {
    const { parts, world, render } = setup({ groups: { core: { collapsed: true } } });
    render();
    const toast = vi.spyOn(parts.chrome, 'toast');
    const dispatch = vi.spyOn(parts.doc, 'dispatch');
    const block = world().querySelector<HTMLElement>('.gblock')!;
    document.elementFromPoint = () => block;
    parts.state.drag = { kind: 'link', table: 'users', col: 'id', now: { x: 40, y: 40 } };
    parts.canvas.onUp();
    expect(dispatch).not.toHaveBeenCalled();
    expect(toast).toHaveBeenCalledWith(expect.stringContaining('core'));
  });

  it('modo Comparar mostra tudo expandido sem mudar o estado salvo e esconde o botão de recolher', () => {
    const { parts, world, render } = setup({ groups: { core: { collapsed: true } } });
    expect(parts.state.scene?.blocks?.length).toBe(1);
    parts.state.diff = { status: 'loading' };
    parts.doc.refreshDetail();
    render();
    expect(parts.state.scene?.blocks ?? []).toEqual([]);
    expect(parts.state.scene?.tables.every((tv) => !tv.collapsed_in)).toBe(true);
    expect(world().querySelector('.gl [data-act="group-toggle"]')).toBeNull();
    // ações recusadas no Comparar
    parts.actions.runAction('ExpandAllGroups');
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
    parts.state.diff = { status: 'off' };
    parts.doc.refreshDetail();
    expect(parts.state.scene?.blocks?.length).toBe(1);
    parts.groups.toggleGroup('core');
    render();
    expect(world().querySelector('.gl [data-act="group-toggle"]')).not.toBeNull();
  });

  it('nome inexistente adicionado ao grupo recolhido no texto não expande o grupo', () => {
    const { parts } = setup({ groups: { core: { collapsed: true } } });
    parts.doc.applyPatch(parts.doc.fullReplace(SOURCE.replace('  b\n}', '  b\n  fantasma\n}')));
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
  });

  it('restaurar snapshot no desfazer não reexpande grupo recolhido', () => {
    const { parts } = setup({ groups: { core: { collapsed: true } } });
    parts.history.pushHistory();
    // remove tabela `b` do grupo e do schema enquanto o grupo está recolhido
    const withoutB = SOURCE.replace(/Table b \{[^}]*\}\n/, '').replace('  b\n', '');
    parts.doc.applyPatch(parts.doc.fullReplace(withoutB));
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
    // desfazer traz `b` de volta ao grupo `core`: o grupo deve continuar recolhido
    parts.history.undo();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
    expect(parts.state.scene?.blocks?.map((b) => b.group)).toEqual(['core']);
  });

  it('renomear TableGroup no texto preserva cor, recolhimento e seleção do bloco (D12)', () => {
    const { parts } = setup({ groups: { core: { collapsed: true, color: '#3b82f6' } } });
    parts.state.selectedBlocks = ['core'];
    parts.doc.applyPatch(parts.doc.fullReplace(SOURCE.replace('TableGroup core {', 'TableGroup billing {')));
    expect(parts.state.extraLayout.groups).toEqual({ billing: { collapsed: true, color: '#3b82f6' } });
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['billing']));
    expect(parts.state.scene?.blocks?.map((b) => b.group)).toEqual(['billing']);
    expect(parts.state.selectedBlocks).toEqual(['billing']);
  });

  it('undo em sala ao vivo restaura só os grupos que o passo mudou', () => {
    const twoGroupsSource = SOURCE + 'TableGroup auth {\n  users\n}\n';
    const { parts, transport } = setup();
    transport.update(twoGroupsSource, { tables: structuredClone(POSITIONS) } as SidecarLayout, {
      saved: true,
      documentId: '/ws/two.dbml',
    });
    vi.spyOn(parts.collab, 'isActive').mockReturnValue(true);
    // usuário local recolhe `core`
    parts.groups.toggleGroup('core');
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
    // peer remoto recolhe `auth`
    parts.state.extraLayout = {
      ...parts.state.extraLayout,
      groups: { core: { collapsed: true }, auth: { collapsed: true } },
    };
    parts.doc.refreshDetail();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core', 'auth']));
    // desfazer o passo local expande só `core`, mantendo `auth` recolhido
    parts.history.undo();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['auth']));
    // refazer volta a recolher só `core`, sem mexer em `auth`
    parts.history.redo();
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core', 'auth']));
  });

  it('estado vindo da sala recolhe sem recarregar', () => {
    const { parts } = setup();
    parts.state.extraLayout = { ...parts.state.extraLayout, groups: { core: { collapsed: true } } };
    parts.doc.refreshDetail();
    expect(parts.state.scene?.blocks?.map((b) => b.group)).toEqual(['core']);
  });

  it('Foco: bloco vizinho não fica esmaecido', () => {
    const { parts, world, render } = setup({ groups: { core: { collapsed: true } } });
    parts.state.selection = ['users'];
    parts.state.focusMode = true;
    render();
    expect(world().querySelector<HTMLElement>('.gblock')!.style.opacity).toBe('');
  });

  it('menu de contexto do bloco tem as ações de grupo e nunca Excluir', () => {
    const { parts, world, render } = setup({ groups: { core: { collapsed: true } } });
    render();
    const block = world().querySelector<HTMLElement>('.gblock')!;
    block.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 50, clientY: 50 }));
    const acts = [...parts.state.wb.querySelectorAll<HTMLElement>('.menu.ctx [data-act]')].map((n) => n.dataset.act);
    expect(acts).toContain('ToggleGroupCollapse');
    expect(acts).toContain('ExpandAllGroups');
    expect(acts).not.toContain('DeleteSelection');
    expect(parts.state.selectedBlocks).toEqual(['core']);
  });

  it('auto-layout usa os blocos da sessão', () => {
    const { parts } = setup({ groups: { core: { collapsed: true } } });
    const session = parts.doc.analysisSession()!;
    const auto = vi.spyOn(session, 'auto_layout' as never);
    parts.doc.relayout(false);
    expect(auto).toHaveBeenCalled();
  });

  it('minimapa e presença da sala usam o bloco', async () => {
    const { parts } = setup({ groups: { core: { collapsed: true } } });
    parts.state.prefs.minimapOpen = true;
    parts.world.renderMinimap();
    expect(parts.state.els['minimap'].querySelectorAll('rect.mm-block').length).toBe(1);
    expect(parts.canvas.nodeRectOfTable('a')).toEqual(
      expect.objectContaining({ x: 32, y: 32, w: parts.state.scene!.blocks![0].w }),
    );
    await frame();
  });
});
