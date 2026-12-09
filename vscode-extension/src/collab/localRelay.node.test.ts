import { chmodSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { COLLAB_RELAY_CLI } from '../constants.js';
import { launchLocalRelay, parseRelayPort } from './localRelay.node.js';

const IS_WINDOWS = process.platform === 'win32';
const FAKE_PORT = 41999;
/** Tempo para o filho encerrar depois de anunciar a porta. */
const CHILD_LIFETIME_MS = 50;
const WAIT_MS = 400;
/** Volume de saída de lixo, bem acima do teto acumulado. */
const NOISE_CHARS = COLLAB_RELAY_CLI.MAX_OUTPUT_CHARS * 4;

const dirs: string[] = [];
afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

/** Cria um "CLI" falso (script Node executável) e devolve o caminho. */
function fakeCli(body: string): string {
  const dir = mkdtempSync(join(tmpdir(), 'dbml-relay-'));
  dirs.push(dir);
  const file = join(dir, 'fake-dbml');
  writeFileSync(file, `#!/usr/bin/env node\n${body}\n`);
  chmodSync(file, 0o755);
  return file;
}

const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

describe('parseRelayPort', () => {
  it('lê a porta da linha anunciada', () => {
    expect(parseRelayPort(`relay listening on http://0.0.0.0:${FAKE_PORT}\n`)).toBe(FAKE_PORT);
    expect(parseRelayPort('nada')).toBeUndefined();
  });
});

describe.skipIf(IS_WINDOWS)('launchLocalRelay (processo filho real)', () => {
  it('saída do filho depois da porta avisa os ouvintes, inclusive os registrados tarde', async () => {
    const cli = fakeCli(
      `console.log('relay listening on http://0.0.0.0:${FAKE_PORT}'); setTimeout(() => process.exit(0), ${CHILD_LIFETIME_MS});`
    );
    const relay = await launchLocalRelay(cli);
    expect(relay.port).toBe(FAKE_PORT);
    let early = 0;
    relay.onExit?.(() => (early += 1));
    await sleep(WAIT_MS);
    expect(early).toBe(1);
    let late = 0;
    relay.onExit?.(() => (late += 1));
    expect(late).toBe(1);
  });

  it('filho que sai antes de anunciar a porta rejeita com a saída acumulada', async () => {
    const cli = fakeCli(`console.error('boom'); process.exit(1);`);
    await expect(launchLocalRelay(cli)).rejects.toThrow(/boom/);
  });

  it('saída gigante antes da porta fica limitada e a porta no rabo ainda é achada', async () => {
    const cli = fakeCli(
      `process.stdout.write('x'.repeat(${NOISE_CHARS})); console.log('\\nrelay listening on http://0.0.0.0:${FAKE_PORT}'); setInterval(() => {}, 1000);`
    );
    const relay = await launchLocalRelay(cli);
    expect(relay.port).toBe(FAKE_PORT);
    relay.stop();
  });
});
