/**
 * Tour guiado e "Novidades": estado persistido e disparo na inicialização.
 */

import { GUIDE_STORAGE_KEY, RAIL_SIDE, TOUR_EXPORT_TARGET, TOUR_TARGET } from '../constants';
import { qualifiedTableName } from '../types';
import { ActionId, catalog } from '../actions';
import { t } from '../i18n';
import { APP_VERSION, GuideState, PRODUCT_GUIDE, TourTarget, decideStartupGuide, pickText } from '../guide';
import { TourController } from '../tour';
import { esc, ICON } from './shared';
import { WorkbenchPart } from './part';

export class GuideController extends WorkbenchPart {
  loadLocalGuideState(): GuideState {
    try {
      const done = localStorage.getItem(GUIDE_STORAGE_KEY.ONBOARDING_DONE) === 'true';
      const seen = localStorage.getItem(GUIDE_STORAGE_KEY.LAST_SEEN_VERSION);
      return { onboardingDone: done, lastSeenVersion: seen && seen.trim() ? seen.trim() : null };
    } catch {
      return { onboardingDone: false, lastSeenVersion: null };
    }
  }

  /** `true` se o app web já passou pela avaliação de 1ª abertura do `sample.dbml`. */
  hasSampleBeenShown(): boolean {
    try {
      return localStorage.getItem(GUIDE_STORAGE_KEY.SAMPLE_SHOWN) === 'true';
    } catch {
      return false;
    }
  }

  /** Registra que a 1ª abertura do `sample.dbml` já foi avaliada neste navegador. */
  markSampleShown(): void {
    try {
      localStorage.setItem(GUIDE_STORAGE_KEY.SAMPLE_SHOWN, 'true');
    } catch {
      /* fallback seguro em memória quando localStorage está indisponível */
    }
  }

  private saveGuideState(next: GuideState): void {
    this.s.guideState = { ...next };
    try {
      localStorage.setItem(GUIDE_STORAGE_KEY.ONBOARDING_DONE, String(next.onboardingDone));
      if (next.lastSeenVersion) localStorage.setItem(GUIDE_STORAGE_KEY.LAST_SEEN_VERSION, next.lastSeenVersion);
    } catch {
      /* fallback seguro em memória quando localStorage está indisponível */
    }
    this.s.transport.saveGuideState?.(this.s.guideState);
  }

  maybeStartGuide(hostState?: GuideState): void {
    if (hostState) this.s.guideState = { ...hostState };
    // modo estreito (#252): não dispara o tour nem marca onboarding como concluído
    if (this.s.guideChecked || !this.s.autoGuide || this.s.narrow) return;
    this.s.guideChecked = true;
    const decision = decideStartupGuide(APP_VERSION, this.s.guideState.onboardingDone, this.s.guideState.lastSeenVersion);
    if (decision === 'tour') {
      this.openTour();
    } else if (decision === 'whats-new') {
      this.openWhatsNew();
    }
  }

  private ensureTourTarget(target: TourTarget): void {
    if (target === TOUR_TARGET.SIDEBAR && !this.s.prefs.sidebar) {
      this.s.prefs.sidebar = true;
      this.s.pane = 'schema';
      this.ctx.render.renderChrome();
    } else if (target === TOUR_TARGET.INSPECTOR) {
      if (this.s.selection.length === 0 && !this.s.selectedEnum && !this.s.selectedRef && this.s.schema.tables.length > 0) {
        this.s.selection = [qualifiedTableName(this.s.schema.tables[0])];
      }
      this.s.prefs.inspector = true;
      this.ctx.render.renderChrome();
    } else if (target === TOUR_TARGET.MINIMAP && !this.ctx.world.minimapShown()) {
      this.s.prefs.minimapOpen = true;
      this.ctx.chrome.renderIslands();
    }
  }

  openTour(): void {
    this.ctx.overlays.closeModal();
    this.ctx.overlays.closeMenus();
    if (!this.s.tour) {
      this.s.tour = new TourController(this.s.wb, PRODUCT_GUIDE.tour, () => this.s.prefs.lang, {
        ensureTarget: (target) => this.ensureTourTarget(target),
        // o alvo da exportação mora no rail: o card abre para o lado de dentro da janela
        placementFor: (step) =>
          step.target === TOUR_EXPORT_TARGET ? (this.s.prefs.railSide === RAIL_SIDE.RIGHT ? 'left' : 'right') : step.placement,
        onFinish: () => {
          this.saveGuideState({ onboardingDone: true, lastSeenVersion: APP_VERSION });
        },
      });
    }
    this.s.tour.start(0);
  }

  openWhatsNew(): void {
    this.s.tour?.close();
    this.ctx.overlays.closeMenus();
    const lang = this.s.prefs.lang;
    // ação do JSON que esta modalidade não conhece não ganha botão "Experimentar"
    const knownActions: ReadonlySet<string> = new Set(catalog().map((e) => e.id));
    const badgeLabel = (kind: 'added' | 'improved' | 'fixed') =>
      kind === 'added' ? t('Novo') : kind === 'improved' ? t('Melhorado') : t('Corrigido');
    const releasesHtml = PRODUCT_GUIDE.releases
      .map(
        (rel) => `
        <section class="wn-rel">
          <div class="wn-rel-hd"><span class="wn-ver">v${esc(rel.version)}</span><span class="wn-date">${esc(rel.date)}</span></div>
          ${rel.highlights
            .map(
              (h) => `
            <div class="wn-item">
              <span class="wn-badge ${h.kind}">${esc(badgeLabel(h.kind))}</span>
              <div class="wn-copy">
                <strong>${esc(pickText(h.title, lang))}</strong>
                <span>${esc(pickText(h.detail, lang))}</span>
              </div>
              ${h.action && knownActions.has(h.action) ? `<button type="button" class="btn ghost" data-wn-action="${esc(h.action)}">${esc(t('Experimentar'))}</button>` : ''}
            </div>`
            )
            .join('')}
        </section>`
      )
      .join('');

    const markSeen = () => {
      this.saveGuideState({ onboardingDone: this.s.guideState.onboardingDone, lastSeenVersion: APP_VERSION });
    };

    const bg = this.ctx.overlays.modal(
      `<div role="dialog" aria-modal="true" aria-labelledby="wn-title" style="display:flex;flex-direction:column;min-height:0">
        <div class="mhd">
          <div>
            <div class="tt" id="wn-title">${esc(t('Novidades da versão {}', APP_VERSION))}</div>
            <div class="st">${esc(t('Histórico de atualizações'))}</div>
          </div>
          <span class="grow"></span>
          <button type="button" class="ib" id="wn-x" aria-label="${esc(t('Fechar'))}" title="${esc(t('Fechar'))}">${ICON('X', 15)}</button>
        </div>
        <div class="wn-list">${releasesHtml}</div>
        <div class="mfooter">
          <button type="button" class="btn ghost" id="wn-tour">${ICON('Info', 13)}${esc(t('Tour guiado'))}</button>
          <span class="grow"></span>
          <button type="button" class="btn primary" id="wn-ok">${esc(t('Entendi'))}</button>
        </div>
      </div>`,
      'w560',
      'mid',
    );
    this.s.whatsNewOpen = true;
    markSeen();

    bg.querySelector('#wn-x')?.addEventListener('click', () => this.ctx.overlays.closeModal());
    bg.querySelector('#wn-ok')?.addEventListener('click', () => this.ctx.overlays.closeModal());
    bg.querySelector('#wn-tour')?.addEventListener('click', () => this.openTour());
    bg.querySelectorAll<HTMLButtonElement>('[data-wn-action]').forEach((btn) =>
      btn.addEventListener('click', () => {
        const act = btn.dataset.wnAction as ActionId | undefined;
        this.ctx.overlays.closeModal();
        if (act) this.ctx.actions.runAction(act);
      })
    );
    (bg.querySelector('#wn-ok') as HTMLElement | null)?.focus();
  }
}
