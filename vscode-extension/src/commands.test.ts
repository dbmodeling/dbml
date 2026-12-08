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

const readJson = (file: string) => JSON.parse(readFileSync(fileURLToPath(new URL(`../${file}`, import.meta.url)), 'utf-8'));
const manifest = readJson('package.json');
const nlsEn: Record<string, string> = readJson('package.nls.json');
const nlsPt: Record<string, string> = readJson('package.nls.pt-br.json');

const FORBIDDEN_DEFAULT_KEYS = new Set(['ctrl+k', 'ctrl+b', 'ctrl+e', 'ctrl+t', 'ctrl+n', 'cmd+k', 'cmd+b', 'cmd+e', 'cmd+t', 'cmd+n']);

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
    for (const kb of keybindings) {
      expect(manifestIds.has(kb.command), kb.command).toBe(true);
      expect(kb.when, kb.command).toBe(WHEN_CLAUSE.ACTIVE_DIAGRAM_EDITOR);
      expect(FORBIDDEN_DEFAULT_KEYS.has(kb.key.toLowerCase()), kb.key).toBe(false);
      if (kb.mac) expect(FORBIDDEN_DEFAULT_KEYS.has(kb.mac.toLowerCase()), kb.mac).toBe(false);
    }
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
