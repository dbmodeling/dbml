import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, EXPORT_ENCODING, EXPORT_IMAGE_FORMAT, parseHostMessage } from '../shared/protocol.js';
import { NATIVE_FLOW_MESSAGE, NATIVE_FLOW_TEXT, WEBVIEW_HTML_MODE } from './constants.js';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { ExportRequests } from './exportRequests.js';
import { parseDiagramMessage } from './messages.js';
import { openEditor } from './test/harness.js';
import { resetMock } from './test/vscode-mock.js';

beforeEach(() => resetMock());

const nativeEditor = () => openEditor(DbmlCustomEditorProvider, { htmlMode: WEBVIEW_HTML_MODE.NATIVE });
const requestOf = (posted: any[]) => posted.find((m) => m.type === DIAGRAM_EVENT.EXPORT_REQUEST);

describe('export_request / export_data: protocolo', () => {
  it('o webview só aceita pedido com id numérico e formato conhecido', () => {
    expect(parseHostMessage({ type: 'export_request', id: 3, format: 'png' })).toEqual({ type: 'export_request', id: 3, format: 'png' });
    for (const bad of [{ id: '3', format: 'png' }, { id: 3, format: 'gif' }, { id: 3 }, { format: 'svg' }]) {
      expect(parseHostMessage({ type: 'export_request', ...bad })).toBeNull();
    }
  });

  it('o host só aceita resposta com id, formato e (dados + codificação | erro)', () => {
    const ok = (raw: object) => parseDiagramMessage({ command: DIAGRAM_COMMAND.EXPORT_DATA, ...raw }).ok;
    expect(ok({ id: 1, format: 'png', encoding: 'base64', data: 'QUJD' })).toBe(true);
    expect(ok({ id: 1, format: 'svg', encoding: 'text', data: '<svg/>' })).toBe(true);
    expect(ok({ id: 1, format: 'jpeg', error: 'canvas tainted' })).toBe(true);
    expect(ok({ format: 'png', encoding: 'base64', data: 'QUJD' })).toBe(false);
    expect(ok({ id: 1, format: 'bmp', encoding: 'base64', data: 'x' })).toBe(false);
    expect(ok({ id: 1, format: 'png', encoding: 'hex', data: 'x' })).toBe(false);
    expect(ok({ id: 1, format: 'png', encoding: 'base64' })).toBe(false);
  });
});

describe('DbmlCustomEditorProvider.requestExport', () => {
  it('envia export_request ao diagrama e resolve com o export_data de mesmo id', async () => {
    const h = await nativeEditor();
    const pending = h.provider.requestExport(h.store.active!.editorId, EXPORT_IMAGE_FORMAT.PNG);
    await vi.waitFor(() => expect(requestOf(h.posted)).toBeDefined());
    const { id, format } = requestOf(h.posted);
    expect(format).toBe('png');

    await h.send({ command: DIAGRAM_COMMAND.EXPORT_DATA, id, format: 'png', encoding: EXPORT_ENCODING.BASE64, data: 'QUJD' });
    await expect(pending).resolves.toEqual({ format: 'png', encoding: 'base64', data: 'QUJD' });
  });

  it('erro devolvido pelo diagrama rejeita com o motivo', async () => {
    const h = await nativeEditor();
    const pending = h.provider.requestExport(h.store.active!.editorId, EXPORT_IMAGE_FORMAT.SVG);
    pending.catch(() => {});
    await vi.waitFor(() => expect(requestOf(h.posted)).toBeDefined());
    await h.send({ command: DIAGRAM_COMMAND.EXPORT_DATA, id: requestOf(h.posted).id, format: 'svg', error: 'sem cena' });
    await expect(pending).rejects.toThrow('sem cena');
  });

  it('editor fechado: rejeita na hora, sem esperar o prazo', async () => {
    const h = await nativeEditor();
    const editorId = h.store.active!.editorId;
    h.disposePanel();
    await expect(h.provider.requestExport(editorId, EXPORT_IMAGE_FORMAT.JPEG)).rejects.toThrow(NATIVE_FLOW_TEXT.IMAGE_NOT_DELIVERED);
  });

  it('o export_data não dispara o diálogo do export_file antigo nem grava arquivo', async () => {
    const h = await nativeEditor();
    const pending = h.provider.requestExport(h.store.active!.editorId, EXPORT_IMAGE_FORMAT.PNG);
    await vi.waitFor(() => expect(requestOf(h.posted)).toBeDefined());
    await h.send({ command: DIAGRAM_COMMAND.EXPORT_DATA, id: requestOf(h.posted).id, format: 'png', encoding: 'base64', data: 'QUJD' });
    await pending;
    expect(h.posted.filter((m) => m.type === DIAGRAM_EVENT.RESULT)).toEqual([]);
  });
});

describe('ExportRequests', () => {
  it('ignora resposta sem pedido ou com formato diferente do pedido', async () => {
    const requests = new ExportRequests();
    const { id, reply } = requests.begin(EXPORT_IMAGE_FORMAT.PNG);
    requests.settle(999, { format: 'png', encoding: 'base64', data: 'x' });
    requests.settle(id, { format: 'svg', encoding: 'text', data: '<svg/>' });
    requests.settle(id, { format: 'png', encoding: 'base64', data: 'QUJD' });
    await expect(reply).resolves.toMatchObject({ data: 'QUJD' });
  });

  it('sem resposta no prazo, rejeita', async () => {
    vi.useFakeTimers();
    try {
      const requests = new ExportRequests();
      const { reply } = requests.begin(EXPORT_IMAGE_FORMAT.SVG, 50);
      const assertion = expect(reply).rejects.toThrow(NATIVE_FLOW_MESSAGE.EXPORT_TIMEOUT);
      await vi.advanceTimersByTimeAsync(50);
      await assertion;
    } finally {
      vi.useRealTimers();
    }
  });
});
