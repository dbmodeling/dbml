// @vitest-environment jsdom
/** Grupos recolhidos (`groups.<nome>.collapsed` do sidecar): leitura, gravação, renomeação e sessão. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { collapsedGroupNames, renameGroupEntry, withGroupCollapsed } from '../src/group-collapse';
import type { SidecarLayout, WasmApi } from '../src/types';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const SOURCE = 'Table a { id int }\nTable b { id int }\nTableGroup core { a\n b }\n';

describe('funções puras do sidecar', () => {
  it('lê só os grupos com collapsed true', () => {
    expect(collapsedGroupNames(undefined)).toEqual(new Set());
    expect(
      collapsedGroupNames({ core: { color: '#111111', collapsed: true }, off: { collapsed: false }, tinto: { color: '#222222' } }),
    ).toEqual(new Set(['core']));
  });

  it('collapsed false não é gravado e entrada vazia some', () => {
    const base = { core: { color: '#111111', collapsed: true }, pay: { collapsed: true } };
    expect(withGroupCollapsed(base, 'core', false)).toEqual({ pay: { collapsed: true }, core: { color: '#111111' } });
    expect(withGroupCollapsed(base, 'pay', false)).toEqual({ core: { color: '#111111', collapsed: true } });
    expect(withGroupCollapsed({ pay: { collapsed: true } }, 'pay', false)).toBeUndefined();
    expect(withGroupCollapsed(undefined, 'novo', true)).toEqual({ novo: { collapsed: true } });
    expect(withGroupCollapsed(undefined, 'novo', false)).toBeUndefined();
  });

  it('renomear leva collapsed e cor juntos', () => {
    const base = { core: { color: '#111111', collapsed: true }, outro: { collapsed: true } };
    expect(renameGroupEntry(base, 'core', 'novo')).toEqual({
      novo: { color: '#111111', collapsed: true },
      outro: { collapsed: true },
    });
    expect(renameGroupEntry(base, 'inexistente', 'x')).toBe(base);
    expect(renameGroupEntry(base, 'core', 'core')).toBe(base);
  });
});

function groupedWasm(): WasmApi {
  const base = fakeWasm();
  const table = (name: string) => ({ name, columns: [{ name: 'id', ty: 'int', pk: true, not_null: true, unique: false }] });
  const analysis = (groups: Array<{ name: string; tables: string[] }>) => ({
    schema: { tables: [table('a'), table('b')], refs: [], groups },
    diagnostics: [],
    enums: [],
  });
  return {
    ...base,
    parse_and_analyze: () => analysis([{ name: 'core', tables: ['a', 'b'] }, { name: 'vazio', tables: [] }]),
  } as unknown as WasmApi;
}

function setup(layout?: SidecarLayout) {
  const saved: SidecarLayout[] = [];
  const transport = Object.assign(fakeTransport(), {
    saveLayout: async (l: SidecarLayout) => {
      saved.push(l);
    },
  });
  const mounted = mount(transport, groupedWasm());
  transport.update(SOURCE, layout, { saved: true, documentId: '/ws/schema.dbml' });
  frame();
  return { ...mounted, transport, saved, parts: partsOf(mounted.workbench) };
}

beforeEach(() => {
  installDomStubs();
  document.body.innerHTML = '';
  localStorage.setItem('dbmodeling.prefs', JSON.stringify({ lang: 'pt-BR' }));
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('estado de sessão do Web', () => {
  it('sidecar com collapsed true abre o grupo recolhido', () => {
    const { parts } = setup({ tables: {}, groups: { core: { collapsed: true }, off: { collapsed: false } } });
    expect(parts.doc.collapsedGroups()).toEqual(new Set(['core']));
  });

  it('recolher e expandir gravam o sidecar sem tocar o texto', async () => {
    const { parts, saved, transport } = setup({ tables: {}, groups: { core: { color: '#111111' } } });
    expect(parts.doc.setGroupCollapsed('core', true)).toBe(true);
    expect(parts.doc.setGroupCollapsed('core', true)).toBe(false);
    await parts.doc.saveLayout();
    expect(saved.at(-1)?.groups).toEqual({ core: { color: '#111111', collapsed: true } });

    expect(parts.doc.setGroupCollapsed('core', false)).toBe(true);
    await parts.doc.saveLayout();
    expect(saved.at(-1)?.groups).toEqual({ core: { color: '#111111' } });
    expect(parts.state.source).toBe(SOURCE);
    expect(transport.patches).toEqual([]);

    // sem cor, o grupo expandido some do arquivo
    parts.state.extraLayout = {};
    parts.doc.setGroupCollapsed('core', true);
    parts.doc.setGroupCollapsed('core', false);
    await parts.doc.saveLayout();
    expect(saved.at(-1)).not.toHaveProperty('groups');
  });

  it('grupo inexistente ou vazio é ignorado ao recolher', () => {
    const { parts } = setup();
    expect(parts.doc.setGroupCollapsed('fantasma', true)).toBe(false);
    expect(parts.doc.setGroupCollapsed('vazio', true)).toBe(false);
    expect(parts.doc.collapsedGroups()).toEqual(new Set());
  });

  it('entrada de grupo inexistente no sidecar não vale, mas é preservada', async () => {
    const { parts, saved } = setup({ tables: {}, groups: { fantasma: { collapsed: true } } });
    expect(parts.doc.collapsedGroups()).toEqual(new Set());
    await parts.doc.saveLayout();
    expect(saved.at(-1)?.groups).toEqual({ fantasma: { collapsed: true } });
  });

  it('renomear o grupo leva o recolhimento junto', () => {
    const { parts } = setup({ tables: {}, groups: { core: { color: '#111111', collapsed: true } } });
    parts.doc.renameGroupLayout('core', 'novo');
    expect(parts.state.extraLayout.groups).toEqual({ novo: { color: '#111111', collapsed: true } });
  });
});
