/**
 * "Hospedar na rede local": sobe `dbml relay --host 0.0.0.0 --port 0` pela CLI instalada e lê a
 * porta anunciada no stdout. Só no extension host Node (o web não tem processos).
 */
import { spawn } from 'node:child_process';
import { networkInterfaces } from 'node:os';
import { COLLAB_RELAY_CLI, COLLAB_TEXT, COLLAB_TIMING } from '../constants.js';
import type { LocalRelay } from './manager.js';

/** Primeiro IPv4 não interno (o endereço que os convidados da LAN usam); loopback se não houver. */
export function lanAddress(): string {
  for (const list of Object.values(networkInterfaces())) {
    for (const info of list ?? []) {
      if (info.family === COLLAB_RELAY_CLI.IPV4_FAMILY && !info.internal) return info.address;
    }
  }
  return COLLAB_RELAY_CLI.LOOPBACK;
}

/** Porta anunciada pelo `run_relay_server` numa linha do stdout, ou `undefined`. */
export function parseRelayPort(output: string): number | undefined {
  const match = COLLAB_RELAY_CLI.LISTEN_RE.exec(output);
  return match ? Number(match[1]) : undefined;
}

export function launchLocalRelay(cliPath: string): Promise<LocalRelay> {
  return new Promise((resolve, reject) => {
    const child = spawn(
      cliPath,
      [COLLAB_RELAY_CLI.SUBCOMMAND, COLLAB_RELAY_CLI.HOST_FLAG, COLLAB_RELAY_CLI.BIND_ALL, COLLAB_RELAY_CLI.PORT_FLAG, COLLAB_RELAY_CLI.EPHEMERAL_PORT],
      { stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true }
    );
    let settled = false;
    let output = '';
    const exitListeners = new Set<() => void>();
    /** O relay já saiu depois de anunciar a porta (ouvintes registrados tarde são avisados na hora). */
    let exitedAfterPort = false;
    /** Mantém só o rabo da saída: depois de achar a porta nada mais é lido, e antes dela cabe pouco. */
    const append = (chunk: Buffer): void => {
      if (settled) return;
      output = (output + chunk.toString()).slice(-COLLAB_RELAY_CLI.MAX_OUTPUT_CHARS);
    };
    const stop = (): void => {
      if (child.exitCode === null) child.kill();
    };
    const fail = (err: Error): void => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      stop();
      reject(err);
    };
    const timer = setTimeout(() => fail(new Error(COLLAB_TEXT.RELAY_TIMEOUT)), COLLAB_TIMING.RELAY_START_TIMEOUT_MS);
    child.stdout?.on('data', (chunk: Buffer) => {
      append(chunk);
      const port = parseRelayPort(output);
      if (port === undefined || settled) return;
      settled = true;
      clearTimeout(timer);
      output = '';
      resolve({
        port,
        lanHost: lanAddress(),
        stop,
        onExit: (listener) => {
          if (exitedAfterPort) listener();
          else exitListeners.add(listener);
        },
      });
    });
    child.stderr?.on('data', append);
    child.on('error', (err) => fail(err));
    child.on('exit', () => {
      if (!settled) {
        fail(new Error(`${COLLAB_TEXT.RELAY_EXITED} ${output.trim()}`.trim()));
        return;
      }
      // Depois da porta: o relay caiu com a sala em uso; a sessão precisa saber.
      exitedAfterPort = true;
      for (const listener of exitListeners) listener();
    });
  });
}
