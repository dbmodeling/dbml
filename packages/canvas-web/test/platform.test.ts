import { describe, expect, it } from 'vitest';
import {
  formatShortcutKeys,
  formatShortcutLabel,
  isMacPlatform,
  isPrimaryModifier,
  modKeyLabel,
} from '../src/platform';

describe('platform modifier helper', () => {
  it('detects macOS via platform, userAgentData, or userAgent', () => {
    expect(isMacPlatform({ platform: 'MacIntel' })).toBe(true);
    expect(isMacPlatform({ userAgentData: { platform: 'macOS' } })).toBe(true);
    expect(isMacPlatform({ userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X)' })).toBe(true);
    expect(isMacPlatform({ platform: 'Linux x86_64' })).toBe(false);
    expect(isMacPlatform({ platform: 'Win32' })).toBe(false);
    expect(isMacPlatform(undefined)).toBe(false);
  });

  it('returns Cmd on macOS and Ctrl on other platforms', () => {
    const mac = { platform: 'MacIntel' };
    const linux = { platform: 'Linux x86_64' };
    expect(modKeyLabel(mac)).toBe('Cmd');
    expect(modKeyLabel(linux)).toBe('Ctrl');
    expect(formatShortcutKeys(['Ctrl', 'S'], mac)).toEqual(['Cmd', 'S']);
    expect(formatShortcutKeys(['Mod', 'Shift', 'S'], mac)).toEqual(['Cmd', 'Shift', 'S']);
    expect(formatShortcutKeys(['Ctrl', 'S'], linux)).toEqual(['Ctrl', 'S']);
    expect(formatShortcutLabel('Fechar · Ctrl+B', mac)).toBe('Fechar · Cmd+B');
    expect(formatShortcutLabel('Fechar · Ctrl+B', linux)).toBe('Fechar · Ctrl+B');
  });

  it('checks metaKey on macOS and ctrlKey elsewhere', () => {
    const mac = { platform: 'MacIntel' };
    const win = { platform: 'Win32' };
    expect(isPrimaryModifier({ ctrlKey: false, metaKey: true }, mac)).toBe(true);
    expect(isPrimaryModifier({ ctrlKey: true, metaKey: false }, mac)).toBe(false);
    expect(isPrimaryModifier({ ctrlKey: true, metaKey: false }, win)).toBe(true);
    expect(isPrimaryModifier({ ctrlKey: false, metaKey: true }, win)).toBe(false);
  });
});
