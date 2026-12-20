import * as path from 'node:path';
import { describe, expect, it } from 'vitest';
import { BRIDGE_SOURCE, resolveBridgeBinary } from './acpBinary.js';

const env = (files: string[], over: Partial<Parameters<typeof resolveBridgeBinary>[0]> = {}) => ({
  extensionPath: path.join('/ext'),
  platform: 'linux',
  arch: 'x64',
  pathEnv: ['/usr/bin', '/opt/dbml'].join(path.delimiter),
  exists: (file: string) => files.includes(file),
  ...over,
});

describe('resolveBridgeBinary', () => {
  it('prefere o dbml empacotado da plataforma e da arquitetura', () => {
    const bundled = path.join('/ext', 'bin', 'linux-x64', 'dbml');
    expect(resolveBridgeBinary(env([bundled, path.join('/opt/dbml', 'dbml')]))).toEqual({ command: bundled, source: BRIDGE_SOURCE.BUNDLED });
  });

  it('no Windows usa dbml.exe, sem shell nem .cmd', () => {
    const bundled = path.join('/ext', 'bin', 'win32-x64', 'dbml.exe');
    expect(resolveBridgeBinary(env([bundled], { platform: 'win32' }))).toEqual({ command: bundled, source: BRIDGE_SOURCE.BUNDLED });
  });

  it('sem o empacotado, cai no dbml do PATH (fallback de desenvolvimento)', () => {
    const onPath = path.join('/opt/dbml', 'dbml');
    expect(resolveBridgeBinary(env([onPath]))).toEqual({ command: onPath, source: BRIDGE_SOURCE.PATH });
  });

  it('plataforma sem binário e sem dbml no PATH: nada a iniciar', () => {
    expect(resolveBridgeBinary(env([path.join('/ext', 'bin', 'darwin-arm64', 'dbml')]))).toBeUndefined();
    expect(resolveBridgeBinary(env([], { pathEnv: undefined }))).toBeUndefined();
  });
});
