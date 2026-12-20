// @vitest-environment jsdom
/** Relação por arraste de coluna (#307): soltar na coluna, no cabeçalho com PK única e sem PK única. */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import * as wasmModule from '../src/wasm/dbml_wasm.js';
import { LINK_DRAG_UI } from '../src/constants';
import type { SidecarLayout, WasmApi } from '../src/types';
import { fakeTransport, installDomStubs, mount, partsOf } from './helpers/harness';

const SOURCE = `Table pedidos {
  id int [pk]
  cliente_ref int
}
Table clientes {
  cliente_id int [pk]
  nome text
}
Table notas {
  texto text
}
`;

const POSITIONS = { pedidos: { x: 32, y: 32 }, clientes: { x: 396, y: 32 }, notas: { x: 760, y: 32 } };

const WASM_LOCAL_PATH = '../src/wasm/dbml_wasm_bg.wasm';
const CLI_ASSETS_DIR = '../../../crates/cli/web/assets';
const WASM_ASSET_PREFIX = 'dbml_wasm_bg-';
const WASM_ASSET_SUFFIX = '.wasm';

const wasm = wasmModule as unknown as WasmApi & { initSync(o: { module: BufferSource }): void };

function readWasmBytes(): Buffer {
  const localPath = resolve(__dirname, WASM_LOCAL_PATH);
  if (existsSync(localPath)) return readFileSync(localPath);
  const assetsDir = resolve(__dirname, CLI_ASSETS_DIR);
  const asset = readdirSync(assetsDir).find((n) => n.startsWith(WASM_ASSET_PREFIX) && n.endsWith(WASM_ASSET_SUFFIX));
  if (!asset) throw new Error(`dbml_wasm_bg.wasm not found in ${localPath} or ${assetsDir}`);
  return readFileSync(resolve(assetsDir, asset));
}

beforeAll(() => {
  wasm.initSync({ module: readWasmBytes() });
});

beforeEach(() => {
  installDomStubs();
  document.body.innerHTML = '';
  localStorage.setItem('dbmodeling.prefs', JSON.stringify({ lang: 'pt-BR' }));
});

afterEach(() => {
  vi.restoreAllMocks();
});

function setup() {
  const transport = fakeTransport();
  const mounted = mount(transport, wasm);
  transport.update(SOURCE, { tables: structuredClone(POSITIONS) } as SidecarLayout, { saved: true, documentId: '/ws/schema.dbml' });
  const parts = partsOf(mounted.workbench);
  const world = () => parts.state.els['world'];
  parts.world.renderWorld();
  const row = (table: string, col: string) =>
    world().querySelector<HTMLElement>(`.row[data-table="${table}"][data-col="${col}"]`)!;
  const header = (table: string) => world().querySelector<HTMLElement>(`.card[data-table="${table}"]`)!;
  /** Arrasta da alça de `pedidos.cliente_ref` e solta sobre `el`. */
  const dropOn = (el: HTMLElement) => {
    document.elementFromPoint = () => el;
    parts.state.drag = { kind: 'link', table: 'pedidos', col: 'cliente_ref', now: { x: 0, y: 0 } };
    parts.canvas.onUp();
  };
  return { parts, row, header, dropOn, world };
}

describe('relação por arraste até a coluna de destino', () => {
  it('soltar na coluna cria a Ref para ela, mesmo sem coluna id no destino', () => {
    const { parts, row, dropOn } = setup();
    dropOn(row('clientes', 'nome'));
    expect(parts.state.source).toContain('Ref: pedidos.cliente_ref > clientes.nome');
    expect(parts.state.source).not.toContain('clientes.id');
    parts.history.undo();
    expect(parts.state.source).toBe(SOURCE);
  });

  it('soltar no cabeçalho usa a PK única do destino', () => {
    const { parts, header, dropOn } = setup();
    dropOn(header('clientes'));
    expect(parts.state.source).toContain('Ref: pedidos.cliente_ref > clientes.cliente_id');
  });

  it('destino sem PK única: nada muda e aparece o aviso', () => {
    const { parts, header, dropOn } = setup();
    const toast = vi.spyOn(parts.chrome, 'toast');
    dropOn(header('notas'));
    expect(parts.state.source).toBe(SOURCE);
    expect(toast).toHaveBeenCalledWith(LINK_DRAG_UI.NEEDS_COLUMN.replace('{}', 'notas'));
  });

  it('durante o arraste a coluna sob o ponteiro fica destacada', () => {
    const { parts, row, world } = setup();
    parts.state.drag = { kind: 'link', table: 'pedidos', col: 'cliente_ref', now: { x: 0, y: 0 } };
    document.elementFromPoint = () => row('clientes', 'nome');
    parts.canvas.onMove(new MouseEvent('mousemove', { clientX: 1, clientY: 1 }));
    parts.world.renderWorld();
    const hi = world().querySelector<HTMLElement>(`.row.${LINK_DRAG_UI.TARGET_CLASS}`);
    expect(hi?.dataset.table).toBe('clientes');
    expect(hi?.dataset.col).toBe('nome');
  });
});
