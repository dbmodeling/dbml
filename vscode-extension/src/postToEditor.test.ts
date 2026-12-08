import { beforeEach, describe, expect, it } from 'vitest';
import { DIAGRAM_EVENT, ELEMENT_KIND } from '../shared/protocol.js';
import { WEBVIEW_HTML_MODE } from './constants.js';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { openEditor } from './test/harness.js';
import { resetMock } from './test/vscode-mock.js';

beforeEach(() => resetMock());

const reveal = { type: DIAGRAM_EVENT.REVEAL, kind: ELEMENT_KIND.TABLE, name: 'a' } as const;

describe('DbmlCustomEditorProvider.postToEditor', () => {
  it('entrega a mensagem ao webview do editor pedido', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { htmlMode: WEBVIEW_HTML_MODE.NATIVE });
    const editorId = h.store.active!.editorId;
    expect(await h.provider.postToEditor(editorId, reveal)).toBe(true);
    expect(h.posted).toContainEqual(reveal);
  });

  it('editor desconhecido ou já fechado: devolve false e não envia', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { htmlMode: WEBVIEW_HTML_MODE.NATIVE });
    const editorId = h.store.active!.editorId;
    const before = h.posted.length;
    expect(await h.provider.postToEditor('nope', reveal)).toBe(false);
    h.disposePanel();
    expect(await h.provider.postToEditor(editorId, reveal)).toBe(false);
    expect(h.posted).toHaveLength(before);
  });
});
