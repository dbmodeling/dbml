// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { catalog } from '../src/actions';
import { COLLAB_SHELL_MODE, DRAFT } from '../src/constants';
import { isPublicDemo } from '../src/demo-mode';
import { setLanguage, t } from '../src/i18n';
import { resolveWsUrl } from '../src/transport';
import type { TextPatch } from '../src/types';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const DEMO_NOTICE = 'Demo: o que você fizer fica só neste navegador. Use Exportar DBML para guardar.';
const SAVE_AGAIN = 'Suas alterações continuam abertas. Tente salvar novamente ou exporte uma cópia em DBML.';
const DRAFT_KEY = `${DRAFT.KEY_PREFIX}doc-1`;

function markDemo(): void {
  const meta = document.createElement('meta');
  meta.name = COLLAB_SHELL_MODE.META_NAME;
  meta.content = COLLAB_SHELL_MODE.META_DEMO;
  document.head.appendChild(meta);
}

function replaceAll(old: string, updated: string): TextPatch {
  return {
    range: { start: { line: 0, character: 0 }, end: { line: 0, character: old.length } },
    byte_start: 0,
    byte_end: new TextEncoder().encode(old).length,
    new_text: updated,
    updated_source: updated,
  };
}

beforeEach(() => {
  installDomStubs();
  document.body.innerHTML = '';
  document.head.querySelectorAll('meta[name="dbml-mode"]').forEach((m) => m.remove());
  localStorage.clear();
});
afterEach(() => {
  vi.useRealTimers();
});

describe('resolveWsUrl', () => {
  it('usa wss:// quando a página é https (proxy TLS, ex. Render)', () => {
    expect(resolveWsUrl({ protocol: 'https:', host: 'demo.example.com' })).toBe('wss://demo.example.com/ws');
  });
  it('usa ws:// em http (localhost)', () => {
    expect(resolveWsUrl({ protocol: 'http:', host: '127.0.0.1:3000' })).toBe('ws://127.0.0.1:3000/ws');
  });
});

describe('isPublicDemo', () => {
  it('só é verdadeiro com a meta dbml-mode=demo', () => {
    expect(isPublicDemo()).toBe(false);
    markDemo();
    expect(isPublicDemo()).toBe(true);
  });
});

describe('aviso de conexão em modo demo', () => {
  it('mostra o aviso neutro, não o vermelho de "edições não serão salvas"', async () => {
    markDemo();
    const transport = fakeTransport();
    const { root } = mount(transport);
    transport.update('Table users { id int }', undefined, { saved: true, documentId: 'doc-1' });
    transport.setConnection('offline');
    await frame();
    const notice = root.querySelector('[data-conn]') as HTMLElement;
    expect(notice.textContent).toContain(t(DEMO_NOTICE));
    expect(notice.dataset.conn).toBe('demo');
    expect(notice.getAttribute('style') ?? '').not.toContain('--danger');
    expect(root.textContent).not.toContain('Edições não serão salvas');
  });

  it('fora da demo mantém o aviso de desconexão', async () => {
    const transport = fakeTransport();
    const { root } = mount(transport);
    transport.update('Table users { id int }', undefined, { saved: true, documentId: 'doc-1' });
    transport.setConnection('offline');
    const notice = root.querySelector('[data-conn]') as HTMLElement;
    expect(notice.dataset.conn).toBe('offline');
  });

  it('não mostra "tente salvar novamente" quando a gravação falha na demo', async () => {
    markDemo();
    const transport = fakeTransport();
    transport.sendPatch = () => Promise.reject(new Error('write failed'));
    const { root, workbench } = mount(transport);
    transport.update('Table users { id int }', undefined, { saved: true, documentId: 'doc-1' });
    partsOf(workbench).doc.applyPatch(replaceAll('Table users { id int }', 'Table accounts { id int }'));
    await frame();
    expect(root.querySelector('#toast')?.textContent ?? '').not.toContain(t(SAVE_AGAIN));
  });
});

describe('rascunho local na demo', () => {
  const SOURCE = 'Table users { id int }';
  const EDITED = 'Table accounts { id int }';

  async function editAndFlush(): Promise<void> {
    vi.useFakeTimers();
    const transport = fakeTransport();
    const { workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    partsOf(workbench).doc.applyPatch(replaceAll(SOURCE, EDITED));
    await vi.advanceTimersByTimeAsync(DRAFT.DEBOUNCE_MS + 1);
    vi.useRealTimers();
  }

  it('grava fonte e layout depois do debounce', async () => {
    markDemo();
    await editAndFlush();
    const stored = JSON.parse(localStorage.getItem(DRAFT_KEY) ?? 'null');
    expect(stored.source).toBe(EDITED);
    expect(stored.layout).toBeTruthy();
  });

  it('não grava fora da demo enquanto o servidor está online', async () => {
    await editAndFlush();
    expect(localStorage.getItem(DRAFT_KEY)).toBeNull();
  });

  it('não grava rascunho acima do limite de tamanho', async () => {
    markDemo();
    vi.useFakeTimers();
    const transport = fakeTransport();
    const { workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    const huge = `Table big { c int }\n${'x'.repeat(DRAFT.MAX_CHARS)}`;
    partsOf(workbench).doc.applyPatch(replaceAll(SOURCE, huge));
    await vi.advanceTimersByTimeAsync(DRAFT.DEBOUNCE_MS + 1);
    vi.useRealTimers();
    expect(localStorage.getItem(DRAFT_KEY)).toBeNull();
  });

  function storeDraft(): void {
    localStorage.setItem(
      DRAFT_KEY,
      JSON.stringify({
        version: DRAFT.VERSION,
        source: EDITED,
        layout: { tables: { accounts: { x: 10, y: 20 } } },
        savedAt: 1,
      }),
    );
  }

  it('oferece restaurar ao abrir de novo e restaura pelo botão', async () => {
    markDemo();
    storeDraft();
    const transport = fakeTransport();
    const { root, workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    const banner = root.querySelector(`#${DRAFT.BANNER_ID}`) as HTMLElement;
    expect(banner).not.toBeNull();
    expect(banner.getAttribute('role')).toBe('region');
    const restore = banner.querySelector(`[data-draft="${DRAFT.ACT_RESTORE}"]`) as HTMLButtonElement;
    restore.click();
    await frame();
    expect(workbench.source).toBe(EDITED);
    expect(transport.patches.at(-1)?.new_text).toBe(EDITED);
    expect(root.querySelector(`#${DRAFT.BANNER_ID}`)).toBeNull();
  });

  it('descarta pelo botão e apaga o rascunho', async () => {
    markDemo();
    storeDraft();
    const transport = fakeTransport();
    const { root, workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    (root.querySelector(`[data-draft="${DRAFT.ACT_DISCARD}"]`) as HTMLButtonElement).click();
    expect(localStorage.getItem(DRAFT_KEY)).toBeNull();
    expect(root.querySelector(`#${DRAFT.BANNER_ID}`)).toBeNull();
    expect(workbench.source).toBe(SOURCE);
  });

  it('Esc no banner descarta o aviso sem apagar o rascunho', async () => {
    markDemo();
    storeDraft();
    const transport = fakeTransport();
    const { root } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    const banner = root.querySelector(`#${DRAFT.BANNER_ID}`) as HTMLElement;
    banner.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(root.querySelector(`#${DRAFT.BANNER_ID}`)).toBeNull();
    expect(localStorage.getItem(DRAFT_KEY)).not.toBeNull();
  });

  it('não oferece nada quando o rascunho é igual ao documento aberto', async () => {
    markDemo();
    localStorage.setItem(DRAFT_KEY, JSON.stringify({ version: DRAFT.VERSION, source: SOURCE, layout: {}, savedAt: 1 }));
    const transport = fakeTransport();
    const { root } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    expect(root.querySelector(`#${DRAFT.BANNER_ID}`)).toBeNull();
  });

  it('gravação pendente do documento carregado não sobrescreve o rascunho oferecido', async () => {
    markDemo();
    storeDraft();
    vi.useFakeTimers();
    const wasm = fakeWasm();
    const analyze = wasm.parse_and_analyze.bind(wasm);
    let drafts: ReturnType<typeof partsOf>['drafts'] | null = null;
    wasm.parse_and_analyze = (source: string) => {
      // a análise do documento recém-aberto pode agendar gravação (ex.: layout) antes do aviso aparecer
      drafts?.schedule({ layoutOnly: true });
      return analyze(source);
    };
    const transport = fakeTransport();
    const { root, workbench } = mount(transport, wasm);
    drafts = partsOf(workbench).drafts;
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    expect(root.querySelector(`#${DRAFT.BANNER_ID}`)).not.toBeNull();
    await vi.advanceTimersByTimeAsync(DRAFT.DEBOUNCE_MS + 1);
    vi.useRealTimers();
    expect(JSON.parse(localStorage.getItem(DRAFT_KEY) ?? 'null').source).toBe(EDITED);
  });

  it('fechar ou recarregar a página antes do debounce grava o rascunho na hora', async () => {
    markDemo();
    vi.useFakeTimers();
    const transport = fakeTransport();
    const { workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    partsOf(workbench).doc.applyPatch(replaceAll(SOURCE, EDITED));
    expect(localStorage.getItem(DRAFT_KEY)).toBeNull();
    window.dispatchEvent(new Event(DRAFT.EVENT_PAGE_HIDE));
    vi.useRealTimers();
    expect(JSON.parse(localStorage.getItem(DRAFT_KEY) ?? 'null').source).toBe(EDITED);
  });

  it('ignora rascunho corrompido', async () => {
    markDemo();
    localStorage.setItem(DRAFT_KEY, '{nao e json');
    const transport = fakeTransport();
    const { root } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    expect(root.querySelector(`#${DRAFT.BANNER_ID}`)).toBeNull();
  });

  it('ações RestoreDraft e DiscardDraft estão na paleta (pt-BR e en)', () => {
    setLanguage('pt-BR');
    const pt = catalog();
    expect(pt.find((a) => a.id === 'RestoreDraft')?.label).toBe('Restaurar rascunho local');
    expect(pt.find((a) => a.id === 'DiscardDraft')?.label).toBe('Descartar rascunho local');
    setLanguage('en');
    const en = catalog();
    expect(en.find((a) => a.id === 'RestoreDraft')?.label).toBe('Restore local draft');
    expect(en.find((a) => a.id === 'DiscardDraft')?.label).toBe('Discard local draft');
    setLanguage('pt-BR');
  });

  it('RestoreDraft pela paleta restaura mesmo após dispensar o banner com Esc', async () => {
    markDemo();
    storeDraft();
    const transport = fakeTransport();
    const { root, workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    const banner = root.querySelector(`#${DRAFT.BANNER_ID}`) as HTMLElement;
    banner.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(root.querySelector(`#${DRAFT.BANNER_ID}`)).toBeNull();

    partsOf(workbench).actions.runAction('RestoreDraft');
    await frame();
    expect(workbench.source).toBe(EDITED);
  });

  it('RestoreDraft e DiscardDraft sem rascunho avisam no toast', () => {
    markDemo();
    const transport = fakeTransport();
    const { root, workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    partsOf(workbench).actions.runAction('RestoreDraft');
    expect(root.querySelector('#toast')?.textContent).toContain(t('Não há rascunho local para este documento.'));
    partsOf(workbench).actions.runAction('DiscardDraft');
    expect(root.querySelector('#toast')?.textContent).toContain(t('Não há rascunho local para este documento.'));
  });

  it('clear() cancela o timer pendente e write() não grava se voltar online', async () => {
    vi.useFakeTimers();
    const transport = fakeTransport();
    const { workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    transport.setConnection('offline');
    partsOf(workbench).doc.applyPatch(replaceAll(SOURCE, EDITED));
    // servidor voltou online antes do debounce disparar
    transport.setConnection('online');
    partsOf(workbench).drafts.onPersisted();
    await vi.advanceTimersByTimeAsync(DRAFT.DEBOUNCE_MS + 1);
    vi.useRealTimers();
    expect(localStorage.getItem(DRAFT_KEY)).toBeNull();
  });

  it('trocar de documento cancela timer pendente, fecha banner antigo e oferece rascunho do novo', async () => {
    markDemo();
    vi.useFakeTimers();
    const doc2Key = `${DRAFT.KEY_PREFIX}doc-2`;
    localStorage.setItem(
      doc2Key,
      JSON.stringify({ version: DRAFT.VERSION, source: 'Table doc2_draft { id int }', layout: { tables: {} }, savedAt: 1 }),
    );
    const transport = fakeTransport();
    const { root, workbench } = mount(transport);
    transport.update(SOURCE, undefined, { saved: true, documentId: 'doc-1' });
    // agenda rascunho para doc-1 e troca para doc-2 antes do debounce vencer
    partsOf(workbench).drafts.schedule();
    transport.update('Table doc2 { id int }', undefined, { saved: true, documentId: 'doc-2' });
    await vi.advanceTimersByTimeAsync(DRAFT.DEBOUNCE_MS + 1);
    vi.useRealTimers();
    // o timer cancelado de doc-1 não sobrescreveu doc-2
    expect(JSON.parse(localStorage.getItem(doc2Key)!).source).toBe('Table doc2_draft { id int }');
    // banner do doc-2 está visível
    expect(root.querySelector(`#${DRAFT.BANNER_ID}`)).not.toBeNull();
  });
});
