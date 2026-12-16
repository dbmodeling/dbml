import { describe, expect, it } from 'vitest';
import {
  clearAllDetailOverrides,
  clearTableDetail,
  cycleDetailFor,
  DETAIL_LEVEL,
  detailOf,
  emptyDetailConfig,
  hasDetailOverride,
  parseDetail,
  renameDetail,
  toSidecarDetail,
  withDetail,
  withDetailDefault,
} from '../src/card-detail';

describe('card-detail', () => {
  it('parses canonical and legacy sidecar formats including a legacy table named "tables"', () => {
    expect(
      parseDetail({
        default: 'keys_only',
        tables: { users: 'full', audit: 'collapsed', redundant: 'keys_only' },
      }),
    ).toEqual({
      default: DETAIL_LEVEL.KEYS_ONLY,
      tables: { audit: DETAIL_LEVEL.COLLAPSED, users: DETAIL_LEVEL.FULL },
    });

    expect(
      parseDetail({
        users: 'keys',
        audit: 'header',
        tables: 'keys',
        ignored: 'unknown',
      }),
    ).toEqual({
      default: DETAIL_LEVEL.FULL,
      tables: {
        audit: DETAIL_LEVEL.COLLAPSED,
        tables: DETAIL_LEVEL.KEYS_ONLY,
        users: DETAIL_LEVEL.KEYS_ONLY,
      },
    });
  });

  it('cycles diagram default when targets is empty and normalizes mixed selections to full first', () => {
    const start = emptyDetailConfig();
    const d1 = cycleDetailFor(start, []);
    expect(d1.target).toBe(DETAIL_LEVEL.KEYS_ONLY);
    expect(d1.config.default).toBe(DETAIL_LEVEL.KEYS_ONLY);

    const mixed = withDetail(emptyDetailConfig(), 'a', DETAIL_LEVEL.KEYS_ONLY);
    const m1 = cycleDetailFor(mixed, ['a', 'b']);
    expect(m1.target).toBe(DETAIL_LEVEL.FULL);
    expect(detailOf(m1.config, 'a')).toBe(DETAIL_LEVEL.FULL);
    expect(detailOf(m1.config, 'b')).toBe(DETAIL_LEVEL.FULL);

    const m2 = cycleDetailFor(m1.config, ['a', 'b']);
    expect(m2.target).toBe(DETAIL_LEVEL.KEYS_ONLY);
    expect(detailOf(m2.config, 'a')).toBe(DETAIL_LEVEL.KEYS_ONLY);
    expect(detailOf(m2.config, 'b')).toBe(DETAIL_LEVEL.KEYS_ONLY);
  });

  it('tracks overrides, renames, clears, and serializes canonically with sorted keys', () => {
    let cfg = withDetailDefault(emptyDetailConfig(), DETAIL_LEVEL.KEYS_ONLY);
    cfg = withDetail(cfg, 'z', DETAIL_LEVEL.COLLAPSED);
    cfg = withDetail(cfg, 'a', DETAIL_LEVEL.FULL);
    expect(hasDetailOverride(cfg, 'z')).toBe(true);
    expect(hasDetailOverride(cfg, 'other')).toBe(false);
    expect(Object.keys(toSidecarDetail(cfg)?.tables ?? {})).toEqual(['a', 'z']);

    cfg = renameDetail(cfg, 'z', 'm');
    expect(hasDetailOverride(cfg, 'z')).toBe(false);
    expect(detailOf(cfg, 'm')).toBe(DETAIL_LEVEL.COLLAPSED);

    cfg = clearTableDetail(cfg, 'm');
    expect(hasDetailOverride(cfg, 'm')).toBe(false);

    cfg = clearAllDetailOverrides(cfg);
    expect(toSidecarDetail(cfg)).toEqual({ default: DETAIL_LEVEL.KEYS_ONLY });
    expect(toSidecarDetail(emptyDetailConfig())).toBeUndefined();
  });

  it('matches the v1 sidecar contract golden payload and deterministic key order', () => {
    const golden = {
      default: 'keys_only',
      tables: {
        'public.users': 'full',
        audit_logs: 'collapsed',
        redundant: 'keys_only',
      },
    };
    const parsed = parseDetail(golden);
    const serialized = toSidecarDetail(parsed);
    expect(serialized).toEqual({
      default: 'keys_only',
      tables: {
        audit_logs: 'collapsed',
        'public.users': 'full',
      },
    });
    expect(Object.keys(serialized?.tables ?? {})).toEqual(['audit_logs', 'public.users']);
  });
});
