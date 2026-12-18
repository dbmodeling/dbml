/**
 * Dados canônicos do Tour Guiado (Spotlight Tour) e do Modal de Novidades (What's New).
 * Importa o mesmo `assets/product-guide.json` embutido no app Desktop (`crates/app/src/guide.rs`).
 */

import rawGuide from '../../../assets/product-guide.json';
import type { ActionId } from './actions';
import type { Language } from './i18n';
import { TOUR_TARGET, TOUR_TARGET_ALIASES, TourTargetId } from './constants';

export type StartupGuide = 'none' | 'tour' | 'whats-new';

export type TourTarget = TourTargetId;

const KNOWN_TOUR_TARGETS: ReadonlySet<string> = new Set(Object.values(TOUR_TARGET));

export function isTourTarget(value: unknown): value is TourTarget {
  return typeof value === 'string' && KNOWN_TOUR_TARGETS.has(value);
}

export type TourPlacement = 'top' | 'bottom' | 'left' | 'right' | 'center';

export type HighlightKind = 'added' | 'improved' | 'fixed';

export interface LocalizedText {
  pt: string;
  en: string;
}

export interface TourStep {
  id: string;
  target: TourTarget;
  placement: TourPlacement;
  title: LocalizedText;
  body: LocalizedText;
}

export interface ReleaseHighlight {
  kind: HighlightKind;
  title: LocalizedText;
  detail: LocalizedText;
  action?: ActionId;
}

export interface ReleaseEntry {
  version: string;
  date: string;
  highlights: ReleaseHighlight[];
}

export interface ProductGuide {
  tour: TourStep[];
  releases: ReleaseEntry[];
}

export interface GuideState {
  onboardingDone: boolean;
  lastSeenVersion: string | null;
}

/**
 * Valida o JSON do guia em tempo de execução: passos com alvo desconhecido são descartados
 * (com aviso no console) em vez de apontar para um elemento que não existe.
 */
export function sanitizeProductGuide(raw: unknown): ProductGuide {
  const guide = raw as ProductGuide;
  const tour = guide.tour.map((step) => {
    const alias = TOUR_TARGET_ALIASES[step.target as string];
    return alias ? { ...step, target: alias } : step;
  }).filter((step) => {
    const ok = isTourTarget(step.target);
    if (!ok) console.warn(`[guide] passo "${step.id}" ignorado: alvo desconhecido "${String(step.target)}"`);
    return ok;
  });
  return { ...guide, tour };
}

export const PRODUCT_GUIDE: ProductGuide = sanitizeProductGuide(rawGuide);

export const APP_VERSION: string = PRODUCT_GUIDE.releases[0]?.version ?? '0.2.0';

export function pickText(text: LocalizedText, lang: Language): string {
  return lang === 'en' ? text.en : text.pt;
}

/**
 * Decide se a abertura do workbench deve exibir o tour (primeira execução),
 * o modal de novidades (após atualização de versão) ou abrir direto no workspace.
 */
export function decideStartupGuide(
  currentVersion: string,
  onboardingDone: boolean,
  lastSeenVersion: string | null | undefined,
): StartupGuide {
  const seen = lastSeenVersion && lastSeenVersion.trim() !== '' ? lastSeenVersion.trim() : null;
  if (!onboardingDone && seen === null) {
    return 'tour';
  }
  if (seen !== currentVersion) {
    return 'whats-new';
  }
  return 'none';
}
