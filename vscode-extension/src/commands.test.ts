import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import * as vscode from 'vscode';
import { ACTION_ID, DIAGRAM_EVENT, ELEMENT_KIND, type ActionId, type HostToDiagram } from '../shared/protocol.js';
import { ACTION_COMMAND_MAP, registerDiagramCommands } from './commands.js';
import {
  BUILTIN_COMMAND,
  COMMAND_ID,
  DIAGRAM_ACTION_COMMAND,
  GO_TO_TABLE_TEXT,
  MANIFEST_COMMAND_IDS,
  NATIVE_FLOW_COMMAND,
  SHORTCUTS_FILTER,
  WHEN_CLAUSE,
} from './constants.js';
import { DiagramEditorStore } from './diagramStore.js';
import { mockState, resetMock } from './test/vscode-mock.js';
import { CONTEXT_MENU } from '../webview/constants.js';

const readJson = (file: string) => JSON.parse(readFileSync(fileURLToPath(new URL(`../${file}`, import.meta.url)), 'utf-8'));
const manifest = readJson('package.json');
const nlsEn: Record<string, string> = readJson('package.nls.json');
const nlsPt: Record<string, string> = readJson('package.nls.pt-br.json');

/** Atalhos padrão do VS Code que a extensão não pode tomar (`ctrl+shift+o` = Go to Symbol in Editor, `ctrl+g` = Go to Line...). */
const FORBIDDEN_DEFAULT_KEYS = new Set(
  ['k', 'b', 'e', 't', 'n', 'p', 'g', 'shift+o', 'shift+g', 'shift+p', 'shift+f', 'shift+m'].flatMap((combo) => [`ctrl+${combo}`, `cmd+${combo}`])
);

function makeContext(): vscode.ExtensionContext {
  return { subscriptions: [] } as unknown as vscode.ExtensionContext;
}

describe('consistência manifesto ↔ constantes (ticket 08)', () => {
  it('cada comando em package.json existe em MANIFEST_COMMAND_IDS e vice-versa', () => {
    const manifestIds: string[] = manifest.contributes.commands.map((c: { command: string }) => c.command);
    expect([...manifestIds].sort()).toEqual([...MANIFEST_COMMAND_IDS].sort());
    expect(new Set(manifestIds).size).toBe(manifestIds.length);
  });

  it('todo comando do manifesto tem categoria "DB Modeling" e título nos dois idiomas', () => {
    for (const cmd of manifest.contributes.commands as Array<{ command: string; title: string; category?: string }>) {
      expect(cmd.category, cmd.command).toBe('DB Modeling');
      const key = cmd.title.replace(/^%|%$/g, '');
      expect(nlsEn[key], `en: ${key}`).toBeTruthy();
      expect(nlsPt[key], `pt-br: ${key}`).toBeTruthy();
    }
  });

  it('todo ActionId tem um comando correspondente no manifesto', () => {
    const manifestIds = new Set(manifest.contributes.commands.map((c: { command: string }) => c.command));
    for (const actionId of Object.values(ACTION_ID)) {
      const commandId = ACTION_COMMAND_MAP[actionId];
      expect(manifestIds.has(commandId), `${actionId} -> ${commandId}`).toBe(true);
    }
  });

  it('editor/title traz os botões esperados em navigation e as ações secundárias no menu "…"', () => {
    const items: Array<{ command: string; when: string; group: string }> = manifest.contributes.menus['editor/title'];
    const byCmd = (id: string) => items.find((m) => m.command === id);

    const navCommands = [COMMAND_ID.OPEN_TEXT_BESIDE, DIAGRAM_ACTION_COMMAND.ZOOM_FIT, NATIVE_FLOW_COMMAND.EXPORT_IMAGE];
    for (const id of navCommands) {
      const entry = byCmd(id);
      expect(entry, id).toBeDefined();
      expect(entry!.when).toBe(WHEN_CLAUSE.ACTIVE_DIAGRAM_EDITOR);
      expect(entry!.group).toMatch(/^navigation@\d+$/);
    }

    const overflowCommands = [
      NATIVE_FLOW_COMMAND.EXPORT_DBML,
      NATIVE_FLOW_COMMAND.EXPORT_CODE,
      DIAGRAM_ACTION_COMMAND.RELAYOUT,
      DIAGRAM_ACTION_COMMAND.FOCUS_MODE,
      NATIVE_FLOW_COMMAND.IMPORT_SQL,
      NATIVE_FLOW_COMMAND.CONNECT_DATABASE,
      COMMAND_ID.SHOW_SHORTCUTS,
    ];
    for (const id of overflowCommands) {
      const entry = byCmd(id);
      expect(entry, id).toBeDefined();
      expect(entry!.when).toBe(WHEN_CLAUSE.ACTIVE_DIAGRAM_EDITOR);
      expect(entry!.group.startsWith('navigation'), id).toBe(false);
    }
  });

  it('ícones principais de editor/title seguem a spec ($(json) = {}, $(screen-full), $(device-camera))', () => {
    const commands: Array<{ command: string; icon?: string }> = manifest.contributes.commands;
    const iconOf = (id: string) => commands.find((c) => c.command === id)?.icon;
    expect(iconOf(COMMAND_ID.OPEN_TEXT_BESIDE)).toBe('$(json)');
    expect(iconOf(DIAGRAM_ACTION_COMMAND.ZOOM_FIT)).toBe('$(screen-full)');
    expect(iconOf(NATIVE_FLOW_COMMAND.EXPORT_IMAGE)).toBe('$(device-camera)');
  });

  it('keybindings usam cláusula when válida e não colidem com atalhos padrão do VS Code', () => {
    const keybindings: Array<{ command: string; key: string; mac?: string; when?: string }> = manifest.contributes.keybindings;
    expect(keybindings.length).toBeGreaterThan(0);
    const manifestIds = new Set(manifest.contributes.commands.map((c: { command: string }) => c.command));
    const allowedWhen = new Set<string>(Object.values(WHEN_CLAUSE));
    for (const kb of keybindings) {
      expect(manifestIds.has(kb.command), kb.command).toBe(true);
      expect(allowedWhen.has(kb.when ?? ''), `${kb.command}: ${kb.when}`).toBe(true);
      expect(FORBIDDEN_DEFAULT_KEYS.has(kb.key.toLowerCase()), kb.key).toBe(false);
      if (kb.mac) expect(FORBIDDEN_DEFAULT_KEYS.has(kb.mac.toLowerCase()), kb.mac).toBe(false);
    }
  });
});

describe('menu do botão direito do diagrama (webview/context)', () => {
  type MenuItem = { command?: string; submenu?: string; when?: string; group?: string };
  const menus: Record<string, MenuItem[]> = manifest.contributes.menus;
  const items = menus['webview/context'];
  const commandIds = new Set<string>(manifest.contributes.commands.map((c: { command: string }) => c.command));
  const sections = Object.values(CONTEXT_MENU.SECTION) as string[];
  const contextKeys: string[] = [CONTEXT_MENU.TABLE_COUNT_KEY, CONTEXT_MENU.GROUPED_KEY, CONTEXT_MENU.READ_ONLY_KEY, CONTEXT_MENU.HAS_GROUPS_KEY];

  const sectionOf = (item: MenuItem): string | undefined => item.when?.match(new RegExp(`${CONTEXT_MENU.SECTION_KEY} == (\\w+)`))?.[1];
  const commandsIn = (section: string) => items.filter((i) => sectionOf(i) === section).map((i) => i.command ?? i.submenu);

  it('todo item usa um comando do manifesto, só aparece no diagrama e em uma seção que o webview anota', () => {
    expect(items.length).toBeGreaterThan(0);
    for (const item of items) {
      if (item.command) expect(commandIds.has(item.command), item.command).toBe(true);
      expect(item.when, item.command ?? item.submenu).toContain(WHEN_CLAUSE.ACTIVE_DIAGRAM_EDITOR);
      expect(sections, item.command ?? item.submenu).toContain(sectionOf(item));
      expect(item.group, item.command ?? item.submenu).toMatch(/^\d+_\w+@\d+$/);
    }
  });

  it('as chaves de contexto dos when são as que o webview escreve em data-vscode-context', () => {
    const used = new Set<string>();
    const all = [...items, ...(menus['dbmodeling.arrangeMenu'] ?? [])];
    for (const item of all) for (const word of item.when?.match(/dbmodeling[A-Z]\w+/g) ?? []) if (!sections.includes(word)) used.add(word);
    for (const key of used) expect(contextKeys, key).toContain(key);
  });

  it('o menu da tabela traz renomear, copiar, recortar, duplicar, ver no DBML, detalhe, alinhar, agrupar, desagrupar e excluir', () => {
    expect(commandsIn(CONTEXT_MENU.SECTION.TABLE)).toEqual(
      expect.arrayContaining([
        DIAGRAM_ACTION_COMMAND.RENAME_SELECTION,
        DIAGRAM_ACTION_COMMAND.COPY,
        DIAGRAM_ACTION_COMMAND.CUT,
        DIAGRAM_ACTION_COMMAND.DUPLICATE,
        COMMAND_ID.OPEN_TEXT_BESIDE,
        DIAGRAM_ACTION_COMMAND.TOGGLE_CARD_DETAIL,
        'dbmodeling.arrangeMenu',
        DIAGRAM_ACTION_COMMAND.GROUP_SELECTION,
        DIAGRAM_ACTION_COMMAND.UNGROUP_SELECTION,
        DIAGRAM_ACTION_COMMAND.DELETE_SELECTION,
      ])
    );
  });

  it('grupo e bloco têm recolher/expandir e "todos", sem Excluir; o fundo traz os "todos" e a tabela agrupada o alternar', () => {
    const toggles = [
      DIAGRAM_ACTION_COMMAND.TOGGLE_GROUP_COLLAPSE,
      DIAGRAM_ACTION_COMMAND.COLLAPSE_ALL_GROUPS,
      DIAGRAM_ACTION_COMMAND.EXPAND_ALL_GROUPS,
    ];
    for (const section of [CONTEXT_MENU.SECTION.GROUP, CONTEXT_MENU.SECTION.BLOCK]) {
      expect(commandsIn(section)).toEqual(expect.arrayContaining(toggles));
      expect(commandsIn(section)).not.toContain(DIAGRAM_ACTION_COMMAND.DELETE_SELECTION);
    }
    expect(commandsIn(CONTEXT_MENU.SECTION.CANVAS)).toEqual(expect.arrayContaining(toggles.slice(1)));
    expect(commandsIn(CONTEXT_MENU.SECTION.TABLE)).toContain(DIAGRAM_ACTION_COMMAND.TOGGLE_GROUP_COLLAPSE);
    for (const cmd of toggles) {
      expect(items.filter((i) => i.command === cmd).every((i) => i.when!.includes(`!${CONTEXT_MENU.READ_ONLY_KEY}`)), cmd).toBe(true);
    }
  });

  it('o menu do fundo traz nova tabela, novo enum, colar, selecionar tudo, auto-layout e ajustar à tela', () => {
    expect(commandsIn(CONTEXT_MENU.SECTION.CANVAS)).toEqual(
      expect.arrayContaining([
        DIAGRAM_ACTION_COMMAND.NEW_TABLE,
        DIAGRAM_ACTION_COMMAND.NEW_ENUM,
        DIAGRAM_ACTION_COMMAND.PASTE,
        DIAGRAM_ACTION_COMMAND.SELECT_ALL,
        DIAGRAM_ACTION_COMMAND.RELAYOUT,
        DIAGRAM_ACTION_COMMAND.ZOOM_FIT,
      ])
    );
  });

  it('o que altera o modelo some no viewer (somente leitura); copiar e selecionar tudo ficam', () => {
    const readOnlyKey = CONTEXT_MENU.READ_ONLY_KEY;
    const guarded = (cmd: string) => items.filter((i) => i.command === cmd).every((i) => i.when!.includes(`!${readOnlyKey}`));
    for (const cmd of [
      DIAGRAM_ACTION_COMMAND.CUT,
      DIAGRAM_ACTION_COMMAND.DUPLICATE,
      DIAGRAM_ACTION_COMMAND.PASTE,
      DIAGRAM_ACTION_COMMAND.DELETE_SELECTION,
      DIAGRAM_ACTION_COMMAND.RENAME_SELECTION,
      DIAGRAM_ACTION_COMMAND.NEW_TABLE,
      DIAGRAM_ACTION_COMMAND.RELAYOUT,
    ]) {
      expect(guarded(cmd), cmd).toBe(true);
    }
    for (const cmd of [DIAGRAM_ACTION_COMMAND.COPY, DIAGRAM_ACTION_COMMAND.SELECT_ALL]) {
      expect(items.filter((i) => i.command === cmd).some((i) => i.when!.includes(readOnlyKey)), cmd).toBe(false);
    }
  });

  it('alinhar exige 2+ tabelas e distribuir 3+ (o submenu só abre com 2+)', () => {
    const submenu = items.find((i) => i.submenu === 'dbmodeling.arrangeMenu')!;
    expect(submenu.when).toContain(`${CONTEXT_MENU.TABLE_COUNT_KEY} >= 2`);
    const arrange = menus['dbmodeling.arrangeMenu'];
    const find = (cmd: string) => arrange.find((i) => i.command === cmd)!;
    expect(find(DIAGRAM_ACTION_COMMAND.DISTRIBUTE_X).when).toContain(`${CONTEXT_MENU.TABLE_COUNT_KEY} >= 3`);
    expect(find(DIAGRAM_ACTION_COMMAND.DISTRIBUTE_Y).when).toContain(`${CONTEXT_MENU.TABLE_COUNT_KEY} >= 3`);
    expect(find(DIAGRAM_ACTION_COMMAND.ALIGN_LEFT).when).not.toContain('>= 3');
  });

  it('o submenu tem rótulo nos dois idiomas e todo comando de ação está na paleta', () => {
    const submenu = manifest.contributes.submenus.find((s: { id: string }) => s.id === 'dbmodeling.arrangeMenu');
    const key = submenu.label.replace(/^%|%$/g, '');
    expect(nlsEn[key]).toBeTruthy();
    expect(nlsPt[key]).toBeTruthy();
    const palette = new Set(menus.commandPalette.map((i) => i.command));
    for (const cmd of Object.values(ACTION_COMMAND_MAP)) expect(palette.has(cmd), cmd).toBe(true);
  });

  it('nenhum keybinding novo rouba atalho do editor de texto (Ctrl+C/X/V/A/D não são contribuídos)', () => {
    const keys: string[] = manifest.contributes.keybindings.map((k: { key: string }) => k.key.toLowerCase());
    for (const key of ['ctrl+c', 'ctrl+x', 'ctrl+v', 'ctrl+a', 'ctrl+d']) expect(keys).not.toContain(key);
  });
});

describe('registerDiagramCommands (ticket 08)', () => {
  let store: DiagramEditorStore;
  let posted: Array<{ editorId: string; message: HostToDiagram }>;
  let poster: { postToEditor: (editorId: string, message: HostToDiagram) => Thenable<boolean> };

  beforeEach(() => {
    resetMock();
    store = new DiagramEditorStore();
    posted = [];
    poster = {
      postToEditor: (editorId, message) => {
        posted.push({ editorId, message });
        return Promise.resolve(true);
      },
    };
    registerDiagramCommands(makeContext(), store, poster);
  });

  const actionCases = (Object.entries(ACTION_COMMAND_MAP) as Array<[ActionId, string]>).filter(
    ([actionId]) => actionId !== ACTION_ID.NEW_TABLE
  );

  const runCommand = async (commandId: string) => {
    const handler = mockState.commandHandlers.get(commandId);
    expect(handler, commandId).toBeDefined();
    return handler!();
  };

  it.each(actionCases)('comando %s envia run_action %s ao editor ativo', async (actionId, commandId) => {
    const editorId = store.register('file:///a.dbml');
    store.setActive(editorId);
    await runCommand(commandId);
    expect(posted).toEqual([{ editorId, message: { type: DIAGRAM_EVENT.RUN_ACTION, id: actionId } }]);
  });

  it('comando de ação sem editor ativo não envia nada', async () => {
    await runCommand(DIAGRAM_ACTION_COMMAND.ZOOM_FIT);
    expect(posted).toEqual([]);
  });

  it('não registra dbmodeling.newTable em duplicidade (já pertence a registerTreeViews)', () => {
    expect(mockState.commandHandlers.has(DIAGRAM_ACTION_COMMAND.NEW_TABLE)).toBe(false);
  });

  it('Ir para tabela lista as tabelas do outline e envia reveal para a escolhida', async () => {
    const editorId = store.register('file:///a.dbml');
    store.setActive(editorId);
    store.setOutline(editorId, {
      groups: [{ name: 'Core', tables: ['users'] }],
      tables: [
        { name: 'users', group: 'Core', columns: [{ name: 'id', type: 'int', pk: true }] },
        { name: 'orders', columns: [{ name: 'id', type: 'int', pk: true }, { name: 'total', type: 'numeric' }] },
      ],
      enums: [],
      refs: [],
    });

    const spy = vi.spyOn(vscode.window, 'showQuickPick').mockImplementation(async (items) => {
      const list = (await Promise.resolve(items)) as Array<{ label: string; description?: string; detail?: string }>;
      expect(list.map((i) => i.label)).toEqual(['users', 'orders']);
      expect(list[0].description).toBe('Core');
      expect(list[0].detail).toBe(GO_TO_TABLE_TEXT.columnsCount(1));
      expect(list[1].detail).toBe(GO_TO_TABLE_TEXT.columnsCount(2));
      return list[1] as never;
    });

    await runCommand(COMMAND_ID.GO_TO_TABLE);
    expect(spy).toHaveBeenCalledTimes(1);
    expect(posted).toEqual([
      { editorId, message: { type: DIAGRAM_EVENT.REVEAL, kind: ELEMENT_KIND.TABLE, name: 'orders' } },
    ]);
  });

  it('Ir para tabela avisa quando não há editor ativo ou não há tabelas', async () => {
    await runCommand(COMMAND_ID.GO_TO_TABLE);
    expect(mockState.messages.infos).toContain(GO_TO_TABLE_TEXT.NO_ACTIVE_DIAGRAM);

    const editorId = store.register('file:///empty.dbml');
    store.setActive(editorId);
    await runCommand(COMMAND_ID.GO_TO_TABLE);
    expect(mockState.messages.infos).toContain(GO_TO_TABLE_TEXT.NO_TABLES);
    expect(posted).toEqual([]);
  });

  it('Ir para tabela cancelado não envia reveal', async () => {
    const editorId = store.register('file:///a.dbml');
    store.setActive(editorId);
    store.setOutline(editorId, {
      groups: [],
      tables: [{ name: 'users', columns: [] }],
      enums: [],
      refs: [],
    });
    vi.spyOn(vscode.window, 'showQuickPick').mockResolvedValueOnce(undefined);
    await runCommand(COMMAND_ID.GO_TO_TABLE);
    expect(posted).toEqual([]);
  });

  it('Atalhos de teclado abre o editor global filtrado por DB Modeling', async () => {
    await runCommand(COMMAND_ID.SHOW_SHORTCUTS);
    expect(mockState.executed).toContainEqual({
      command: BUILTIN_COMMAND.OPEN_KEYBINDINGS,
      args: [SHORTCUTS_FILTER],
    });
  });
});
