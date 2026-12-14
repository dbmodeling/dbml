import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT } from '../shared/protocol.js';
import { nodeCliHost } from './cliHost.node.js';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { fakeContext, openEditor } from './test/harness.js';
import { mockState, resetMock, Uri } from './test/vscode-mock.js';

beforeEach(() => resetMock());

describe('DbmlCustomEditorProvider', () => {
  it('ao abrir um .dbml e receber "ready", envia "init" com o texto', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'Table users {\n  id int\n}\n' });
    await h.send({ command: DIAGRAM_COMMAND.READY });

    const init = h.posted.find((m) => m.type === DIAGRAM_EVENT.INIT);
    expect(init).toBeDefined();
    expect(init.source).toBe('Table users {\n  id int\n}\n');
    expect(init.documentId).toBe('file:///ws/schema.dbml');
    expect(init.saved).toBe(true);
  });

  it('carrega o sidecar de layout existente no primeiro init', async () => {
    mockState.files.set(
      'file:///ws/schema.dbml.layout.json',
      new TextEncoder().encode(JSON.stringify({ positions: { users: { x: 1, y: 2 } } }))
    );
    const h = await openEditor(DbmlCustomEditorProvider);
    await h.send({ command: DIAGRAM_COMMAND.READY });
    expect(h.posted.find((m) => m.type === DIAGRAM_EVENT.INIT).layout).toEqual({ positions: { users: { x: 1, y: 2 } } });
  });

  it('apply_patch aplica o patch e confirma com "result" trazendo a nova versão', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'abc' });
    await h.send({
      command: DIAGRAM_COMMAND.APPLY_PATCH,
      id: 7,
      base_version: h.document.version,
      patch: {
        range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
        new_text: 'X',
        expected_source: 'abc',
      },
    });
    expect(h.document.version).toBe(2);
    expect(h.posted).toContainEqual({ type: DIAGRAM_EVENT.RESULT, id: 7, version: 2 });
  });

  it('apply_patch com texto desatualizado responde erro', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'abc' });
    await h.send({
      command: DIAGRAM_COMMAND.APPLY_PATCH,
      id: 8,
      base_version: h.document.version,
      patch: {
        range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
        new_text: 'X',
        expected_source: 'outro texto',
      },
    });
    const result = h.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === 8);
    expect(result.error).toMatch(/changed outside/);
  });
});

describe('área de transferência do sistema', () => {
  it('clipboard_write grava o texto e confirma com result', async () => {
    const h = await openEditor(DbmlCustomEditorProvider);
    await h.send({ command: DIAGRAM_COMMAND.CLIPBOARD_WRITE, id: -1, text: 'Table a {}' });
    expect(mockState.clipboardText).toBe('Table a {}');
    expect(h.posted).toContainEqual({ type: DIAGRAM_EVENT.RESULT, id: -1 });
  });

  it('clipboard_read devolve o texto atual com o mesmo id', async () => {
    mockState.clipboardText = 'Table b {}';
    const h = await openEditor(DbmlCustomEditorProvider);
    await h.send({ command: DIAGRAM_COMMAND.CLIPBOARD_READ, id: -2 });
    expect(h.posted).toContainEqual({ type: DIAGRAM_EVENT.CLIPBOARD_TEXT, id: -2, text: 'Table b {}' });
  });

  it('clipboard_write com texto inválido é descartado e responde erro', async () => {
    const h = await openEditor(DbmlCustomEditorProvider);
    mockState.clipboardText = 'intacto';
    await h.send({ command: DIAGRAM_COMMAND.CLIPBOARD_WRITE, id: -3, text: 42 });
    expect(mockState.clipboardText).toBe('intacto');
    expect(h.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === -3)?.error).toMatch(/invalid/i);
  });
});

describe('versão do documento (#51)', () => {
  const patch = {
    range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
    new_text: 'X',
    expected_source: 'abc',
  };

  it('"init" leva document.version', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'abc' });
    h.document.version = 5;
    await h.send({ command: DIAGRAM_COMMAND.READY });
    expect(h.posted.find((m) => m.type === DIAGRAM_EVENT.INIT).version).toBe(5);
  });

  it('apply_patch com versão velha é rejeitado sem tocar no documento e reenvia externalChange', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'abc' });
    await h.send({ command: DIAGRAM_COMMAND.READY });
    const staleVersion = h.document.version;
    h.document.text = 'abc!';
    h.document.version = staleVersion + 1;
    h.posted.length = 0;
    let applied = false;
    mockState.afterApplyEdit = () => void (applied = true);

    await h.send({
      command: DIAGRAM_COMMAND.APPLY_PATCH,
      id: 9,
      base_version: staleVersion,
      patch: { ...patch, expected_source: 'abc!' },
    });

    expect(applied).toBe(false);
    expect(h.document.getText()).toBe('abc!');
    const resync = h.posted.find((m) => m.type === DIAGRAM_EVENT.EXTERNAL_CHANGE);
    expect(resync).toMatchObject({ source: 'abc!', version: staleVersion + 1 });
    const result = h.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === 9);
    expect(result.error).toMatch(/version/);
    expect(mockState.messages.warnings).toHaveLength(0);
  });

  it('versão velha é rejeitada mesmo com o texto esperado igual ao atual', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'abc' });
    const staleVersion = h.document.version;
    h.document.version = staleVersion + 1;
    await h.send({ command: DIAGRAM_COMMAND.APPLY_PATCH, id: 1, base_version: staleVersion, patch });
    expect(h.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === 1).error).toMatch(/version/);
    expect(h.document.version).toBe(staleVersion + 1);
  });

  it('mudança só de versão (texto igual) ainda gera externalChange', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'a' });
    await h.send({ command: DIAGRAM_COMMAND.READY });
    h.posted.length = 0;
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      h.document.version += 2;
      mockState.textListeners.forEach((l) => l({ document: h.document }));
      vi.advanceTimersByTime(100);
      expect(h.posted.find((m) => m.type === DIAGRAM_EVENT.EXTERNAL_CHANGE).version).toBe(3);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('validação das mensagens da Webview', () => {
  it('apply_patch malformado responde erro e não toca no documento', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'abc' });
    await h.send({ command: DIAGRAM_COMMAND.APPLY_PATCH, id: 1, base_version: 1, patch: { range: null, new_text: 1 } });
    expect(h.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === 1).error).toMatch(/invalid patch/);
  });

  it('diagnostics malformado é descartado', async () => {
    const h = await openEditor(DbmlCustomEditorProvider);
    await h.send({ command: DIAGRAM_COMMAND.DIAGNOSTICS, diagnostics: [{ severity: 'error', message: 'x' }] });
    await h.send({ command: DIAGRAM_COMMAND.DIAGNOSTICS, diagnostics: 'x' });
    expect(h.diagnosticSets).toHaveLength(0);
  });

  it('diagnostics válido vira Diagnostic', async () => {
    const h = await openEditor(DbmlCustomEditorProvider);
    const range = { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } };
    await h.send({ command: DIAGRAM_COMMAND.DIAGNOSTICS, diagnostics: [{ severity: 'warning', message: 'm', range }] });
    expect(h.diagnosticSets).toHaveLength(1);
    expect(h.diagnosticSets[0].list).toHaveLength(1);
  });

  it('export_file com nome fora do padrão não abre diálogo nem grava', async () => {
    const h = await openEditor(DbmlCustomEditorProvider);
    mockState.saveDialogResult = Uri.file('/tmp/out.svg');
    await h.send({ command: DIAGRAM_COMMAND.EXPORT_FILE, id: 2, filename: '../../etc/passwd', content: 'x', isBinary: false });
    expect(mockState.files.has('file:///tmp/out.svg')).toBe(false);
    expect(h.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === 2).error).toMatch(/filename/);
  });

  it('comando desconhecido, legado ou mensagem não-objeto é ignorado e registrado no log', async () => {
    const h = await openEditor(DbmlCustomEditorProvider);
    await h.send({ command: 'rm_rf' });
    await h.send({ command: 'save_session', session: {} });
    await h.send({ command: 'git_base' });
    await h.send(null);
    await h.send('x');
    expect(h.posted).toHaveLength(0);
    expect(h.logLines.length).toBeGreaterThanOrEqual(5);
  });
});

describe('sincronização de texto com a webview', () => {
  const changed = (h: { document: { uri: Uri } }) => mockState.textListeners.forEach((l) => l({ document: h.document }));

  afterEach(() => vi.useRealTimers());

  it('rajada de alterações vira um único externalChange', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'a' });
    await h.send({ command: DIAGRAM_COMMAND.READY });
    h.posted.length = 0;
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    for (const t of ['ab', 'abc', 'abcd']) {
      h.document.text = t;
      h.document.isDirty = true;
      changed(h);
    }
    vi.advanceTimersByTime(100);
    const changes = h.posted.filter((m) => m.type === DIAGRAM_EVENT.EXTERNAL_CHANGE);
    expect(changes).toHaveLength(1);
    expect(changes[0].source).toBe('abcd');
  });

  it('não reenvia quando texto e estado de salvo não mudaram', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'a' });
    await h.send({ command: DIAGRAM_COMMAND.READY });
    h.posted.length = 0;
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    changed(h);
    vi.advanceTimersByTime(100);
    expect(h.posted).toHaveLength(0);
  });

  it('aba oculta não recebe externalChange; ao voltar, o ready reenvia com update', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'a' });
    await h.send({ command: DIAGRAM_COMMAND.READY });
    h.posted.length = 0;
    h.panel.visible = false;
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    h.document.text = 'novo';
    changed(h);
    vi.advanceTimersByTime(100);
    expect(h.posted).toHaveLength(0);
    h.panel.visible = true;
    vi.useRealTimers();
    await h.send({ command: DIAGRAM_COMMAND.READY });
    expect(h.posted.find((m) => m.type === DIAGRAM_EVENT.UPDATE).source).toBe('novo');
  });
});

describe('registro do editor', () => {
  it('não retém o contexto da webview quando a aba fica oculta (DOM, SVG e Wasm são liberados)', () => {
    const { context } = fakeContext();
    DbmlCustomEditorProvider.register(context, { delete() {} } as never, nodeCliHost);
    const reg = mockState.registeredEditors.find((r) => r.viewType === 'dbmodeling.editor');
    expect(reg).toBeDefined();
    expect(reg!.options.webviewOptions.retainContextWhenHidden).toBeFalsy();
  });
});

describe('falhas de gravação visíveis ao usuário', () => {
  const layout = { positions: { a: { x: 1, y: 2 } } };

  it('falha ao gravar o sidecar avisa uma vez por arquivo, com a causa', async () => {
    const h = await openEditor(DbmlCustomEditorProvider);
    mockState.writeError = new Error('EACCES: permission denied');
    await h.send({ command: DIAGRAM_COMMAND.SAVE_LAYOUT, id: 1, layout });
    await h.send({ command: DIAGRAM_COMMAND.SAVE_LAYOUT, id: 2, layout });
    expect(mockState.messages.warnings).toHaveLength(1);
    expect(mockState.messages.warnings[0].message).toContain('EACCES: permission denied');
    expect(mockState.messages.warnings[0].message).toContain('schema.dbml');
    expect(h.posted.filter((m) => m.type === DIAGRAM_EVENT.RESULT && m.error)).toHaveLength(2);
  });

  it('sidecar gravado com sucesso não avisa', async () => {
    const h = await openEditor(DbmlCustomEditorProvider);
    await h.send({ command: DIAGRAM_COMMAND.SAVE_LAYOUT, id: 1, layout });
    expect(mockState.messages.warnings).toHaveLength(0);
  });

  it('applyEdit recusado avisa uma vez por arquivo', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'abc' });
    mockState.applyEditResult = false;
    const patch = {
      range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
      new_text: 'X',
      expected_source: 'abc',
    };
    await h.send({ command: DIAGRAM_COMMAND.APPLY_PATCH, id: 1, base_version: h.document.version, patch });
    await h.send({ command: DIAGRAM_COMMAND.APPLY_PATCH, id: 2, base_version: h.document.version, patch });
    expect(mockState.messages.warnings).toHaveLength(1);
    expect(mockState.messages.warnings[0].message).toMatch(/could not apply/i);
  });

  it('conflito de texto desatualizado não gera aviso (é fluxo normal de reconciliação)', async () => {
    const h = await openEditor(DbmlCustomEditorProvider, { text: 'abc' });
    await h.send({
      command: DIAGRAM_COMMAND.APPLY_PATCH,
      id: 1,
      base_version: h.document.version,
      patch: { range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } }, new_text: 'X', expected_source: 'zzz' },
    });
    expect(mockState.messages.warnings).toHaveLength(0);
  });
});

describe('mock de Uri', () => {
  it('joinPath resolve ".." como o vscode.Uri real', () => {
    expect(Uri.joinPath(Uri.file('/ws/sub/schema.dbml'), '..', 'out.svg').path).toBe('/ws/sub/out.svg');
  });
});
