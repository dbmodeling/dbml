/**
 * Onde está o `dbml` que roda o `acp-bridge` (ADR 0015): primeiro um `bin/<plataforma>-<arquitetura>/dbml[.exe]`
 * dentro da extensão (o release publica um `.vsix` único, sem ele), depois o do PATH (instalado com o Desktop; é também
 * o fallback de desenvolvimento: `cargo build -p dbml-cli` e `target/debug` no PATH).
 * Funções puras: o sistema de arquivos entra por `exists`.
 */
import * as path from 'node:path';
import { AGENT_BRIDGE } from './constants.js';

export interface BridgeBinaryEnv {
  extensionPath: string;
  platform: string;
  arch: string;
  /** Valor de `PATH` (`undefined` = sem PATH). */
  pathEnv: string | undefined;
  exists(file: string): boolean;
}

export const BRIDGE_SOURCE = { BUNDLED: 'bundled', PATH: 'path' } as const;
export type BridgeSource = (typeof BRIDGE_SOURCE)[keyof typeof BRIDGE_SOURCE];

export interface BridgeBinary {
  command: string;
  source: BridgeSource;
}

const executableName = (platform: string): string =>
  platform === AGENT_BRIDGE.WINDOWS_PLATFORM ? AGENT_BRIDGE.WINDOWS_EXECUTABLE : AGENT_BRIDGE.EXECUTABLE;

/** Pasta do pacote por plataforma, com o mesmo nome dos alvos do `vsce package --target`. */
export const bundledDir = (platform: string, arch: string): string => `${platform}-${arch}`;

export function resolveBridgeBinary(env: BridgeBinaryEnv): BridgeBinary | undefined {
  const name = executableName(env.platform);
  const bundled = path.join(env.extensionPath, AGENT_BRIDGE.BIN_DIR, bundledDir(env.platform, env.arch), name);
  if (env.exists(bundled)) return { command: bundled, source: BRIDGE_SOURCE.BUNDLED };
  for (const dir of (env.pathEnv ?? '').split(path.delimiter)) {
    if (!dir) continue;
    const candidate = path.join(dir, name);
    if (env.exists(candidate)) return { command: candidate, source: BRIDGE_SOURCE.PATH };
  }
  return undefined;
}
