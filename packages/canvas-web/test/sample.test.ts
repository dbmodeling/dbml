// @vitest-environment jsdom
/**
 * Comportamento do `sample.dbml` na Web (CLI):
 * - abre automaticamente apenas na 1ª abertura quando o workspace está vazio;
 * - nunca sobrescreve um projeto que já tem arquivos `.dbml`;
 * - modo virtual em memória: edições/arrastos no exemplo nunca enviam patches ou layout ao host;
 * - botão "Ver exemplo" ("Show sample") disponível na tela vazia e no painel de Arquivos.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { GUIDE_STORAGE_KEY, SAMPLE_DOC_NAME, VIRTUAL_SAMPLE_DOC_ID } from '../src/constants';
import { SAMPLE_DBML } from '../src/sample-dbml';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount, partsOf } from './helpers/harness';

beforeEach(() => {
  installDomStubs();
  localStorage.clear();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('sample.dbml na primeira abertura e botão Ver exemplo', () => {
  it('abre sample.dbml automaticamente na 1ª abertura com workspace vazio e nunca reabre na 2ª', async () => {
    const firstTransport = fakeTransport();
    const first = mount(firstTransport, fakeWasm());
    firstTransport.update('', undefined, {
      title: 'schema.dbml',
      documentId: '/tmp/empty/schema.dbml',
      files: [],
      emptyWorkspace: true,
    });
    await frame();

    const firstState = partsOf(first.workbench).state;
    expect(firstState.title).toBe(SAMPLE_DOC_NAME);
    expect(firstState.source).toBe(SAMPLE_DBML);
    expect(firstState.virtualSample).toBe(true);
    expect(firstState.documentId).toBe(VIRTUAL_SAMPLE_DOC_ID);
    expect(localStorage.getItem(GUIDE_STORAGE_KEY.SAMPLE_SHOWN)).toBe('true');

    // Segunda abertura no mesmo navegador: NÃO reabre o sample.dbml sozinho
    const secondTransport = fakeTransport();
    const second = mount(secondTransport, fakeWasm());
    secondTransport.update('', undefined, {
      title: 'schema.dbml',
      documentId: '/tmp/empty/schema.dbml',
      files: [],
      emptyWorkspace: true,
    });
    await frame();

    const secondState = partsOf(second.workbench).state;
    expect(secondState.title).toBe('schema.dbml');
    expect(secondState.source).toBe('');
    expect(secondState.virtualSample).toBe(false);
  });

  it('não abre sample.dbml automaticamente quando o projeto já tem arquivo .dbml, mas mantém o botão acessível', async () => {
    const transport = fakeTransport();
    const { root, workbench } = mount(transport, fakeWasm());
    const userSource = 'Table accounts {\n  id int [pk]\n}\n';
    transport.update(userSource, undefined, {
      title: 'app.dbml',
      documentId: '/proj/app.dbml',
      files: [{ name: 'app.dbml', path: '/proj/app.dbml', active: true }],
      emptyWorkspace: false,
    });
    await frame();

    const state = partsOf(workbench).state;
    expect(state.title).toBe('app.dbml');
    expect(state.source).toBe(userSource);
    expect(state.virtualSample).toBe(false);
    expect(localStorage.getItem(GUIDE_STORAGE_KEY.SAMPLE_SHOWN)).toBe('true');

    // Botão disponível na tela vazia (#empty) e no painel de Arquivos
    expect(root.querySelector('#empty [data-act="OpenSample"]')).not.toBeNull();
    workbench.runAction('ShowFiles');
    await frame();
    expect(root.querySelector('#sidebar [data-act="OpenSample"]')).not.toBeNull();
  });

  it('modo virtual do exemplo nunca envia patches nem sidecar ao host e permite voltar ao projeto', async () => {
    const transport = fakeTransport();
    const saveLayoutSpy = vi.spyOn(transport, 'saveLayout');
    const { root, workbench } = mount(transport, fakeWasm());
    const userSource = 'Table accounts {\n  id int [pk]\n}\n';
    transport.update(userSource, undefined, {
      title: 'app.dbml',
      documentId: '/proj/app.dbml',
      files: [{ name: 'app.dbml', path: '/proj/app.dbml', active: true }],
    });
    await frame();

    workbench.runAction('OpenSample');
    await frame();

    const parts = partsOf(workbench);
    expect(parts.state.virtualSample).toBe(true);
    expect(parts.state.title).toBe(SAMPLE_DOC_NAME);

    // Edição e layout no exemplo ficam somente em memória
    parts.doc.applyPatch(parts.doc.fullReplace(`${SAMPLE_DBML}\n// edit`));
    await parts.doc.saveLayout();
    expect(transport.patches).toHaveLength(0);
    expect(saveLayoutSpy).not.toHaveBeenCalled();

    // No painel de Arquivos, nenhum arquivo do projeto fica marcado como ativo durante o exemplo
    workbench.runAction('ShowFiles');
    await frame();
    const fileBtn = root.querySelector<HTMLButtonElement>('#sidebar [data-act="open-file"]');
    expect(fileBtn).not.toBeNull();
    expect(fileBtn?.getAttribute('aria-current')).toBe('false');

    // Voltar para o arquivo real do projeto sai do modo virtual sem conflito
    transport.update(userSource, undefined, {
      title: 'app.dbml',
      documentId: '/proj/app.dbml',
      files: [{ name: 'app.dbml', path: '/proj/app.dbml', active: true }],
    });
    await frame();
    expect(parts.state.virtualSample).toBe(false);
    expect(parts.state.title).toBe('app.dbml');
    expect(parts.state.documentId).toBe('/proj/app.dbml');
    expect(parts.state.source).toBe(userSource);
  });
});
