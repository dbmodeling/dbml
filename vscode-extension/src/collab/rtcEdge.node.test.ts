import { chmodSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { COLLAB_RTC_EDGE } from '../constants.js';
import { requestDirectInvite, submitDirectAnswer, type RtcEdgeConfig } from './rtcEdge.js';
import { launchRtcEdge } from './rtcEdge.node.js';

const IS_WINDOWS = process.platform === 'win32';
const FAKE_PORT = 41777;
const WAIT_MS = 500;
const TOKEN = 'tok-0123456789abcdef';
const CONFIG: RtcEdgeConfig = { mode: COLLAB_RTC_EDGE.MODE.DIRECT_HOST, edge_token: TOKEN, room_key: 'segredo-da-sala' };

const dirs: string[] = [];
afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

/** Cria um `dbml` falso (script Node executável) e devolve o caminho. */
function fakeCli(body: string): string {
  const dir = mkdtempSync(join(tmpdir(), 'dbml-edge-'));
  dirs.push(dir);
  const file = join(dir, 'fake-dbml');
  writeFileSync(file, `#!/usr/bin/env node\n${body}\n`);
  chmodSync(file, 0o755);
  return file;
}

/** Edge falso: lê a config no stdin, anuncia a porta e responde a comandos; sai no EOF do stdin. */
const FAKE_EDGE = `
const readline = require('node:readline');
const rl = readline.createInterface({ input: process.stdin });
const out = (e) => process.stdout.write(JSON.stringify(e) + '\\n');
let first = true;
rl.on('line', (line) => {
  const msg = JSON.parse(line);
  if (first) {
    first = false;
    // Ecoa se o argv/env vazou o segredo e se a config chegou pelo stdin.
    const leaked = process.argv.join(' ').includes(msg.room_key) || JSON.stringify(process.env).includes(msg.room_key);
    out({ event: 'listening', port: ${FAKE_PORT}, mode: msg.mode, host_key: leaked ? 'LEAK' : 'HK' });
    out({ event: 'transport', via: 'rtc' });
    return;
  }
  if (msg.cmd === 'create_direct_invite') out({ event: 'direct_invite', link: 'http://x/#o=1', upgrade_id: 'u1', role: msg.role, expires_in_ms: 1000 });
  if (msg.cmd === 'accept_answer') out(msg.code === 'ruim' ? { event: 'error', code: 'direct_failed', message: 'resposta inválida' } : { event: 'direct_accepted', link_id: 'L1' });
});
rl.on('close', () => process.exit(0));
`;

describe.skipIf(IS_WINDOWS)('launchRtcEdge (processo filho real)', () => {
  it('manda a config só pelo stdin, lê a porta e acompanha o status do caminho', async () => {
    const edge = await launchRtcEdge(fakeCli(FAKE_EDGE), CONFIG);
    expect(edge.port).toBe(FAKE_PORT);
    expect(edge.hostKey).toBe('HK');
    expect(edge.mode).toBe(COLLAB_RTC_EDGE.MODE.DIRECT_HOST);
    expect(edge.wsUrl('sala 1')).toBe(`ws://127.0.0.1:${FAKE_PORT}/ws/room/sala%201?edge_token=${TOKEN}`);
    await new Promise((resolve) => setTimeout(resolve, WAIT_MS / 5));
    expect(edge.status).toBe('rtc');
    edge.stop();
  });

  it('comandos de convite e resposta; erro do edge rejeita com o código', async () => {
    const edge = await launchRtcEdge(fakeCli(FAKE_EDGE), CONFIG);
    const invite = await requestDirectInvite(edge, 'viewer');
    expect(invite).toEqual({ link: 'http://x/#o=1', upgradeId: 'u1', role: 'viewer', expiresInMs: 1000 });
    await expect(submitDirectAnswer(edge, 'ok')).resolves.toBe('L1');
    await expect(submitDirectAnswer(edge, 'ruim')).rejects.toMatchObject({ code: 'direct_failed', message: 'resposta inválida' });
    edge.stop();
  });

  it('stop fecha o stdin: o filho sai e os ouvintes (inclusive tardios) são avisados', async () => {
    const edge = await launchRtcEdge(fakeCli(FAKE_EDGE), CONFIG);
    let early = 0;
    edge.onExit(() => (early += 1));
    edge.stop();
    await new Promise((resolve) => setTimeout(resolve, WAIT_MS));
    expect(early).toBe(1);
    let late = 0;
    edge.onExit(() => (late += 1));
    expect(late).toBe(1);
  });

  it('filho que sai antes de anunciar a porta rejeita com o stderr', async () => {
    await expect(launchRtcEdge(fakeCli(`console.error('boom'); process.exit(1);`), CONFIG)).rejects.toThrow(/boom/);
  });

  it('ignora linhas que não são eventos conhecidos', async () => {
    const cli = fakeCli(
      `console.log('lixo'); console.log(JSON.stringify({event:'desconhecido'})); console.log(JSON.stringify({event:'listening',port:${FAKE_PORT},mode:'guest'})); setInterval(()=>{},1000);`
    );
    const edge = await launchRtcEdge(cli, CONFIG);
    expect(edge.port).toBe(FAKE_PORT);
    edge.stop();
  });
});
