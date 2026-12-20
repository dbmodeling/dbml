import { beforeEach, describe, expect, it } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, type DiagramToHost } from '../shared/protocol.js';
import { NATIVE_FLOW_COMMAND } from './constants.js';
import { ackFor, runSharedCommand, type SharedCommandContext } from './hostCommands.js';
import { mockState, resetMock } from './test/vscode-mock.js';

const ctx: SharedCommandContext = {
  getDocument: () => {
    throw new Error('não devia abrir documento');
  },
  resync: () => {},
  warn: () => {},
};

describe('hostCommands', () => {
  beforeEach(() => resetMock());

  it('import_sql é compartilhado; comando específico de um roteador não é', async () => {
    expect(await runSharedCommand({ command: DIAGRAM_COMMAND.IMPORT_SQL }, ctx)).toBe(true);
    expect(mockState.executed).toEqual([{ command: NATIVE_FLOW_COMMAND.IMPORT_SQL, args: [] }]);
    expect(await runSharedCommand({ command: DIAGRAM_COMMAND.READY }, ctx)).toBe(false);
    expect(await runSharedCommand({ command: DIAGRAM_COMMAND.NEW_TABLE }, ctx)).toBe(false);
  });

  it('ackFor: só comandos confirmáveis com id; apply_patch leva a versão', () => {
    const patch = { range: { start: { line: 0, character: 0 }, end: { line: 0, character: 0 } }, new_text: '', expected_source: '' };
    const apply: DiagramToHost = { command: DIAGRAM_COMMAND.APPLY_PATCH, id: 1, base_version: 3, patch };
    expect(ackFor(apply, 4)).toEqual({ type: DIAGRAM_EVENT.RESULT, id: 1, version: 4 });
    expect(ackFor({ ...apply, id: undefined }, 4)).toBeUndefined();
    expect(ackFor({ command: DIAGRAM_COMMAND.IMPORT_SQL, id: 2 }, 4)).toBeUndefined();
    expect(ackFor({ command: DIAGRAM_COMMAND.CLIPBOARD_WRITE, id: 5, text: 'x' }, 4)).toEqual({ type: DIAGRAM_EVENT.RESULT, id: 5 });
  });
});
