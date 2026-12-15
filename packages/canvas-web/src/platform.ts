/**
 * Detecção única do modificador de atalhos por plataforma (`Cmd` no macOS, `Ctrl` nos demais).
 */

import { PLATFORM } from './constants';

export interface PlatformNavigatorLike {
  platform?: string;
  userAgent?: string;
  userAgentData?: { platform?: string };
}

export interface ModifierEventLike {
  ctrlKey: boolean;
  metaKey: boolean;
}

/**
 * Retorna `true` quando o host atual é macOS / Apple Silicon / Darwin.
 */
export function isMacPlatform(
  nav: PlatformNavigatorLike | undefined = typeof navigator !== 'undefined' ? navigator : undefined
): boolean {
  if (!nav) return false;
  const candidate = nav.userAgentData?.platform || nav.platform || nav.userAgent || '';
  return PLATFORM.MAC_RE.test(candidate);
}

/**
 * Rótulo do modificador primário da plataforma (`'Cmd'` no macOS, `'Ctrl'` nos demais).
 */
export function modKeyLabel(nav?: PlatformNavigatorLike): string {
  return isMacPlatform(nav) ? PLATFORM.MOD_MAC : PLATFORM.MOD_OTHER;
}

/**
 * Retorna `true` quando o modificador primário da plataforma (`Cmd` no macOS, `Ctrl` nos demais) está pressionado.
 */
export function isPrimaryModifier(e: ModifierEventLike, nav?: PlatformNavigatorLike): boolean {
  return isMacPlatform(nav) ? e.metaKey : e.ctrlKey;
}

/**
 * Formata um vetor de teclas substituindo `'Mod'` ou `'Ctrl'` pelo modificador da plataforma atual.
 */
export function formatShortcutKeys(keys: readonly string[], nav?: PlatformNavigatorLike): string[] {
  const mod = modKeyLabel(nav);
  return keys.map((k) => (k === PLATFORM.MOD_TOKEN || k === PLATFORM.MOD_OTHER ? mod : k));
}

/**
 * Formata uma dica de atalho em texto (ex.: `'Ctrl+S'` -> `'Cmd+S'` no macOS).
 */
export function formatShortcutLabel(shortcut: string, nav?: PlatformNavigatorLike): string {
  const mod = modKeyLabel(nav);
  return shortcut.replace(/\b(?:Mod|Ctrl)\b/g, mod);
}
