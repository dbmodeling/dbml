/**
 * Rascunho local do documento (`localStorage`): guarda DBML + layout com debounce e oferece restaurar ao abrir de novo.
 * Ativo na demo pública (`isPublicDemo`) e, fora dela, só enquanto o servidor está inalcançável: edições feitas sem
 * conexão não somem num recarregamento. Quando o servidor volta a gravar, o rascunho é apagado.
 */

import { DRAFT } from '../constants';
import { isPublicDemo } from '../demo-mode';
import { t } from '../i18n';
import type { SidecarLayout } from '../types';
import { esc } from './shared';
import { WorkbenchPart } from './part';

interface StoredDraft {
  version: number;
  source: string;
  layout: SidecarLayout;
  savedAt: number;
}

export class DraftController extends WorkbenchPart {
  private timer: number | null = null;
  private banner: HTMLElement | null = null;
  private offered: StoredDraft | null = null;

  private key(): string {
    return `${DRAFT.KEY_PREFIX}${this.s.documentId ?? DRAFT.DEFAULT_DOC}`;
  }

  private enabled(): boolean {
    return isPublicDemo() || this.s.connection === 'offline';
  }

  /** Leitura tolerante: JSON inválido, versão antiga ou formato inesperado viram "sem rascunho". */
  private load(): StoredDraft | null {
    try {
      const raw = window.localStorage.getItem(this.key());
      if (!raw) return null;
      const parsed = JSON.parse(raw) as Partial<StoredDraft>;
      if (parsed.version !== DRAFT.VERSION || typeof parsed.source !== 'string') return null;
      return { version: DRAFT.VERSION, source: parsed.source, layout: parsed.layout ?? { tables: {} }, savedAt: Number(parsed.savedAt) || 0 };
    } catch {
      return null;
    }
  }

  private cancelTimer(): void {
    if (this.timer !== null) {
      window.clearTimeout(this.timer);
      this.timer = null;
    }
  }

  /** Cancela gravação pendente e dispensa o banner ao trocar de documento (sem apagar o rascunho do anterior). */
  cancelPending(): void {
    this.cancelTimer();
    this.dismissBanner();
  }

  clear(): void {
    this.cancelTimer();
    try {
      window.localStorage.removeItem(this.key());
    } catch {
      // armazenamento indisponível: nada a limpar
    }
  }

  /** Agenda a gravação (debounce). Alterações só de layout não passam por cima de um rascunho ainda não decidido. */
  schedule(options?: { layoutOnly?: boolean }): void {
    if (this.s.destroyed || !this.enabled()) return;
    if (this.banner) {
      if (options?.layoutOnly) return;
      this.dismissBanner();
    }
    if (this.timer !== null) window.clearTimeout(this.timer);
    this.timer = window.setTimeout(() => this.write(), DRAFT.DEBOUNCE_MS);
  }

  /** Grava já a edição ainda dentro do debounce (a aba está fechando ou recarregando e o timer não chegaria a disparar). */
  flush(): void {
    if (this.timer === null) return;
    this.cancelTimer();
    this.write();
  }

  private write(): void {
    this.timer = null;
    if (this.s.destroyed || !this.enabled()) return;
    const source = this.s.source;
    if (source.length > DRAFT.MAX_CHARS) {
      console.warn('Draft skipped: document exceeds the local draft size limit.');
      return;
    }
    const draft: StoredDraft = {
      version: DRAFT.VERSION,
      source,
      layout: this.ctx.doc.currentLayout(),
      savedAt: Date.now(),
    };
    try {
      window.localStorage.setItem(this.key(), JSON.stringify(draft));
    } catch (error) {
      console.warn('Draft not saved:', error);
    }
  }

  /** O servidor gravou: fora da demo o rascunho local deixa de valer. */
  onPersisted(): void {
    if (isPublicDemo() || this.s.connection !== 'online') return;
    this.clear();
  }

  /** Documento recém-aberto: mostra o aviso de restauração se há rascunho diferente do texto aberto. */
  offerRestore(): void {
    this.dismissBanner();
    const draft = this.load();
    if (!draft || draft.source === this.s.source) return;
    this.offered = draft;
    // o rascunho oferecido ainda não foi decidido: gravação agendada pelo documento recém-aberto não o sobrescreve
    this.cancelTimer();
    const banner = document.createElement('div');
    banner.id = DRAFT.BANNER_ID;
    banner.className = 'draft-banner ui';
    banner.setAttribute('role', 'region');
    banner.setAttribute('aria-label', t('Rascunho local'));
    banner.innerHTML = `<span class="draft-msg">${esc(t('Há um rascunho deste documento guardado neste navegador.'))}</span>`
      + `<button type="button" class="btn sm" ${DRAFT.ACT_ATTR}="${DRAFT.ACT_RESTORE}">${esc(t('Restaurar'))}</button>`
      + `<button type="button" class="btn sm" ${DRAFT.ACT_ATTR}="${DRAFT.ACT_DISCARD}">${esc(t('Descartar'))}</button>`;
    banner.addEventListener('click', (e) => {
      const act = (e.target as HTMLElement).closest<HTMLElement>(`[${DRAFT.ACT_ATTR}]`)?.getAttribute(DRAFT.ACT_ATTR);
      if (act === DRAFT.ACT_RESTORE) this.restore();
      else if (act === DRAFT.ACT_DISCARD) this.discard();
    });
    banner.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      this.dismissBanner();
    });
    // primeiro filho: é a primeira parada de Tab, sem roubar o foco do canvas
    this.s.wb.prepend(banner);
    this.banner = banner;
  }

  /** Aplica o rascunho como uma edição normal (um passo de desfazer, gravada no servidor se houver). */
  restore(): void {
    const draft = this.offered ?? this.load();
    this.dismissBanner();
    if (!draft) {
      this.ctx.chrome.toast(t('Não há rascunho local para este documento.'));
      return;
    }
    const doc = this.ctx.doc;
    this.ctx.history.pushHistory();
    doc.applyLayout(draft.layout);
    const patch = doc.fullReplace(draft.source);
    doc.applyPatch(patch);
    doc.queueSaveLayout();
    this.ctx.render.renderAll();
  }

  discard(): void {
    const hadDraft = this.offered !== null || this.load() !== null;
    this.dismissBanner();
    this.clear();
    this.ctx.chrome.toast(t(hadDraft ? 'Rascunho local descartado.' : 'Não há rascunho local para este documento.'));
  }

  private dismissBanner(): void {
    this.banner?.remove();
    this.banner = null;
    this.offered = null;
  }

  destroy(): void {
    this.cancelTimer();
    this.dismissBanner();
  }
}
