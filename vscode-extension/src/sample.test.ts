import { beforeEach, describe, expect, it, vi } from 'vitest';
import * as vscode from 'vscode';
import { GLOBAL_STATE_KEY, SAMPLE_MEDIA_PATH } from './constants.js';
import { maybeOpenFirstRunSample, openSampleDocument } from './sample.js';
import { mockState, resetMock } from './test/vscode-mock.js';

const EXTENSION_URI = vscode.Uri.file('/ext');
const SAMPLE_TEXT = 'Table users {\n  id int [pk]\n}\n';

function makeContext(initial: Record<string, unknown> = {}) {
  const store = new Map<string, unknown>(Object.entries(initial));
  return {
    extensionUri: EXTENSION_URI,
    globalState: {
      keys: () => [...store.keys()],
      get: <T>(key: string, defaultValue?: T): T => (store.has(key) ? (store.get(key) as T) : (defaultValue as T)),
      update: async (key: string, value: unknown): Promise<void> => {
        store.set(key, value);
      },
      setKeysForSync: () => {},
    },
    store,
  };
}

beforeEach(() => {
  resetMock();
  const sampleUri = vscode.Uri.joinPath(EXTENSION_URI, ...SAMPLE_MEDIA_PATH);
  mockState.files.set(sampleUri.toString(), new TextEncoder().encode(SAMPLE_TEXT));
});

describe('sample.dbml na extensão VS Code', () => {
  it('abre sample.dbml automaticamente na 1ª ativação quando não há .dbml no workspace e nunca reabre na 2ª', async () => {
    const context = makeContext();
    const openInCanvas = vi.fn(async () => {});

    const openedFirst = await maybeOpenFirstRunSample(context, {
      findDbmlFiles: async () => [],
      openInCanvas,
      hasUserAction: () => false,
      hasActiveDiagram: () => false,
      hasOpenDbmlDocument: () => false,
    });
    expect(openedFirst).toBe(true);
    expect(openInCanvas).toHaveBeenCalledTimes(1);
    expect(context.store.get(GLOBAL_STATE_KEY.SAMPLE_SHOWN)).toBe(true);
    expect(mockState.openedDocuments).toHaveLength(1);
    expect(mockState.openedDocuments[0].language).toBe('dbml');
    expect(mockState.openedDocuments[0].content).toBe(SAMPLE_TEXT);
    expect(mockState.openedDocuments[0].uri.scheme).toBe('untitled');

    // Segunda ativação: não reabre automaticamente
    const openedSecond = await maybeOpenFirstRunSample(context, {
      findDbmlFiles: async () => [],
      openInCanvas,
      hasUserAction: () => false,
      hasActiveDiagram: () => false,
      hasOpenDbmlDocument: () => false,
    });
    expect(openedSecond).toBe(false);
    expect(openInCanvas).toHaveBeenCalledTimes(1);
  });

  it('não abre sample.dbml automaticamente na 1ª ativação quando o projeto já tem arquivos .dbml', async () => {
    const context = makeContext();
    const openInCanvas = vi.fn(async () => {});

    const opened = await maybeOpenFirstRunSample(context, {
      findDbmlFiles: async () => [vscode.Uri.file('/proj/schema.dbml')],
      openInCanvas,
      hasUserAction: () => false,
      hasActiveDiagram: () => false,
      hasOpenDbmlDocument: () => false,
    });
    expect(opened).toBe(false);
    expect(openInCanvas).not.toHaveBeenCalled();
    expect(context.store.get(GLOBAL_STATE_KEY.SAMPLE_SHOWN)).toBe(true);
  });

  it('openSampleDocument continua sempre disponível mesmo depois da 1ª ativação e sem tocar no disco', async () => {
    const context = makeContext({ [GLOBAL_STATE_KEY.SAMPLE_SHOWN]: true });
    const openInCanvas = vi.fn(async () => {});

    const uri = await openSampleDocument(context, openInCanvas);
    expect(uri.scheme).toBe('untitled');
    expect(openInCanvas).toHaveBeenCalledWith(uri);
    expect(mockState.openedDocuments[0].content).toBe(SAMPLE_TEXT);
  });
});
