import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { DIAGRAM_EDITOR_VIEW_TYPE, NATIVE_FLOW_COMMAND } from './constants.js';

const read = (file: string) => JSON.parse(readFileSync(fileURLToPath(new URL(`../${file}`, import.meta.url)), 'utf-8'));
const manifest = read('package.json');
const nls = read('package.nls.json');
const nlsPt = read('package.nls.pt-br.json');

const COMMANDS = Object.values(NATIVE_FLOW_COMMAND);
const IN_DIAGRAM_EDITOR = `activeCustomEditorId == ${DIAGRAM_EDITOR_VIEW_TYPE}`;

describe('manifesto: importar, conectar e exportar (ticket 11)', () => {
  it('o viewType da constante é o do editor customizado', () => {
    expect(manifest.contributes.customEditors[0].viewType).toBe(DIAGRAM_EDITOR_VIEW_TYPE);
  });

  it.each(COMMANDS)('%s é comando da categoria "DB Modeling", com ícone codicon e título nos dois idiomas', (id) => {
    const command = manifest.contributes.commands.find((c: { command: string }) => c.command === id);
    expect(command, id).toBeDefined();
    expect(command.category).toBe('DB Modeling');
    expect(command.icon).toMatch(/^\$\([a-z-]+\)$/);
    const key = String(command.title).replace(/^%|%$/g, '');
    expect(nls[key], key).toBeTruthy();
    expect(nlsPt[key], key).toBeTruthy();
  });

  it('o editor/title mostra Exportar imagem em navigation e o resto no menu "…", só no editor de diagrama', () => {
    const items: Array<{ command: string; when: string; group: string }> = manifest.contributes.menus['editor/title'];
    const byCommand = (id: string) => items.find((m) => m.command === id)!;
    expect(byCommand(NATIVE_FLOW_COMMAND.EXPORT_IMAGE).group).toMatch(/^navigation@\d+$/);
    for (const id of [
      NATIVE_FLOW_COMMAND.EXPORT_DBML,
      NATIVE_FLOW_COMMAND.EXPORT_CODE,
      NATIVE_FLOW_COMMAND.IMPORT_SQL,
      NATIVE_FLOW_COMMAND.CONNECT_DATABASE,
    ]) {
      expect(byCommand(id).group.startsWith('navigation'), id).toBe(false);
    }
    for (const id of [
      NATIVE_FLOW_COMMAND.EXPORT_IMAGE,
      NATIVE_FLOW_COMMAND.EXPORT_DBML,
      NATIVE_FLOW_COMMAND.EXPORT_CODE,
      NATIVE_FLOW_COMMAND.IMPORT_SQL,
      NATIVE_FLOW_COMMAND.CONNECT_DATABASE,
    ]) {
      expect(byCommand(id).when, id).toBe(IN_DIAGRAM_EDITOR);
    }
  });

  it('Exportar só aparece na command palette com um diagrama ativo; importar e conectar sempre', () => {
    const palette: Array<{ command: string; when: string }> = manifest.contributes.menus.commandPalette;
    expect(palette.find((m) => m.command === NATIVE_FLOW_COMMAND.EXPORT)?.when).toBe('dbmodeling.diagramActive');
    expect(palette.some((m) => m.command === NATIVE_FLOW_COMMAND.IMPORT_SQL)).toBe(false);
    expect(palette.some((m) => m.command === NATIVE_FLOW_COMMAND.CONNECT_DATABASE)).toBe(false);
  });
});
