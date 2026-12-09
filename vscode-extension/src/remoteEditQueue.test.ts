import { describe, expect, it } from 'vitest';
import { RemoteEditQueue, computeMinimalEdit } from './remoteEditQueue.js';
import { buildDiagramHtml } from './diagramHtml.js';

describe('RemoteEditQueue & minimal diff (Live Collab VS Code parity)', () => {
  it('computes minimal single-range edits and returns null when unchanged', () => {
    expect(computeMinimalEdit('Table users {}', 'Table users {}')).toBeNull();
    const diff = computeMinimalEdit(
      'Table users {\n  id int\n}\n',
      'Table users {\n  id int [pk]\n}\n',
    );
    expect(diff).toEqual({
      startOffset: 22,
      endOffset: 22,
      insertText: ' [pk]',
    });
  });

  it('serializes concurrent remote edits and suppresses echo loops without dropping local typing', async () => {
    const queue = new RemoteEditQueue();
    let docText = 'Table users {\n  id int\n}\n';
    const echoedEvents: string[] = [];

    const onDidChangeTextDocument = (next: string) => {
      docText = next;
      if (!queue.isApplying) {
        echoedEvents.push(next);
      }
    };

    const p1 = queue.enqueue(async () => {
      expect(queue.isApplying).toBe(true);
      await new Promise((r) => setTimeout(r, 15));
      onDidChangeTextDocument('Table users {\n  id int [pk]\n}\n');
    });

    const p2 = queue.enqueue(async () => {
      expect(queue.isApplying).toBe(true);
      onDidChangeTextDocument('Table users {\n  id int [pk]\n  email varchar\n}\n');
    });

    await Promise.all([p1, p2]);
    expect(queue.isApplying).toBe(false);
    // Remote edits must NOT echo back into Y.Text
    expect(echoedEvents).toEqual([]);
    expect(docText).toContain('email varchar');

    // Subsequent local typing MUST propagate normally
    onDidChangeTextDocument(`${docText}\nTable orders { id int }\n`);
    expect(echoedEvents).toHaveLength(1);
    expect(echoedEvents[0]).toContain('Table orders');
  });

  it('o webview não abre sockets: a sala ao vivo roda no extension host (CSP sem ws:/wss:)', () => {
    const html = buildDiagramHtml({
      nonce: 'abc123',
      cspSource: 'vscode-webview://test',
      wasmScriptUri: 'wasm.js',
      diagramScriptUri: 'diagram.js',
    });
    expect(html).toContain('connect-src vscode-webview://test');
    expect(html).not.toMatch(/connect-src[^;]*wss?:/);
  });
});
