import { beforeEach, describe, expect, it } from 'vitest';
import * as vscode from 'vscode';
import { createBridgeFiles } from './acpBridgeFiles.js';
import { mockState, resetMock, Position, type Uri, type WorkspaceEdit } from './test/vscode-mock.js';

const URI = vscode.Uri.file('/ws/schema.dbml') as unknown as Uri;

function openDocument(text: string) {
  const lines = text.split('\n');
  mockState.textDocuments.set(URI.toString(), {
    uri: URI,
    getText: () => text,
    lineCount: lines.length,
    lineAt: (n: number) => ({ range: { end: new Position(n, lines[n].length) } }),
  });
}

describe('arquivos do agente pelo buffer (20.4)', () => {
  beforeEach(() => resetMock());

  it('lê o documento aberto do buffer, não do disco', async () => {
    openDocument('Table do_buffer {}\n');
    expect(await createBridgeFiles().read('/ws/schema.dbml')).toBe('Table do_buffer {}\n');
  });

  it('arquivo fechado: lê null e deixa a gravação para o disco do bridge', async () => {
    const files = createBridgeFiles();
    expect(await files.read('/ws/outro.dbml')).toBeNull();
    expect(await files.write('/ws/outro.dbml', 'x')).toBe(false);
    expect(mockState.files.size).toBe(0);
  });

  it('a escrita do documento aberto vira WorkspaceEdit sobre o texto inteiro (desfazer nativo)', async () => {
    openDocument('Table a {}\nTable b {}');
    let applied: WorkspaceEdit | undefined;
    mockState.afterApplyEdit = (edit) => void (applied = edit);

    expect(await createBridgeFiles().write('/ws/schema.dbml', 'Table nova {}\n')).toBe(true);

    expect(applied?.replacements).toHaveLength(1);
    const [replacement] = applied?.replacements ?? [];
    expect(replacement.uri.toString()).toBe(URI.toString());
    expect(replacement.text).toBe('Table nova {}\n');
    expect(replacement.range.start).toEqual(new Position(0, 0));
    expect(replacement.range.end).toEqual(new Position(1, 'Table b {}'.length));
    // Nada foi gravado direto no disco: só o editor muda, e o undo do VS Code a desfaz.
    expect(mockState.files.size).toBe(0);
  });

  it('o VS Code recusar a edição vira erro para o agente', async () => {
    openDocument('a');
    mockState.applyEditResult = false;
    await expect(createBridgeFiles().write('/ws/schema.dbml', 'b')).rejects.toThrow();
  });
});
