import { afterEach, describe, expect, it, vi } from 'vitest';
import { AcpBridge, type BridgeFiles } from './acpBridge.js';
import { AGENT_BRIDGE } from './constants.js';
import { FakeBridgeProcess } from './test/fakeBridgeProcess.js';
import { AGENT_EVENT, BRIDGE_FS, CONNECTION_STATE, type AgentEvent } from '../shared/agent.js';

const FakeProcess = FakeBridgeProcess;

function start(files: Partial<BridgeFiles> = {}) {
  const proc = new FakeProcess();
  const events: AgentEvent[] = [];
  const log: string[] = [];
  const bridge = new AcpBridge({
    spawn: (command, args) => {
      proc.command = command;
      proc.args = args;
      return proc;
    },
    command: '/ext/bin/dbml',
    root: '/ws',
    files: { read: async () => null, write: async () => false, ...files },
    log: { appendLine: (line) => void log.push(line) },
    onEvent: (event) => void events.push(event),
  });
  return { proc, bridge, events, log };
}

afterEach(() => vi.useRealTimers());

describe('AcpBridge: processo do agente', () => {
  it('inicia o dbml com o subcomando e a raiz como argumentos separados (sem shell)', () => {
    const { proc } = start();
    expect(proc.command).toBe('/ext/bin/dbml');
    expect(proc.args).toEqual([AGENT_BRIDGE.SUBCOMMAND, AGENT_BRIDGE.ROOT_FLAG, '/ws']);
  });

  it('manda comandos em JSON de uma linha e entrega os eventos do stdout, mesmo em pedaços', () => {
    const { proc, bridge, events } = start();
    expect(bridge.send({ type: 'listAgents' })).toBe(true);
    expect(proc.written).toEqual(['{"type":"listAgents"}\n']);
    proc.stdout('{"type":"textDelta","te');
    proc.stdout('xt":"oi"}\n{"type":"turnCompleted","stopReason":"end_turn"}\n');
    expect(events).toEqual([
      { type: AGENT_EVENT.TEXT_DELTA, text: 'oi' },
      { type: AGENT_EVENT.TURN_COMPLETED, stopReason: 'end_turn' },
    ]);
  });

  it('o stderr vai para o log (e não para a view)', () => {
    const { proc, events, log } = start();
    proc.stderr('aviso 1\naviso 2\n');
    expect(log).toEqual(['aviso 1', 'aviso 2']);
    expect(events).toEqual([]);
  });

  it('linha que não é JSON vai para o log e não derruba nada', () => {
    const { proc, events, log } = start();
    proc.stdout('lixo\n{"type":"plan","entries":[]}\n');
    expect(log).toEqual(['lixo']);
    expect(events).toEqual([{ type: AGENT_EVENT.PLAN, entries: [] }]);
  });

  it('o fim inesperado do processo vira Disconnected mais um erro com o final do stderr', () => {
    const { proc, bridge, events } = start();
    proc.stderr('panic: algo\n');
    proc.end(3);
    expect(events[0]).toEqual({ type: AGENT_EVENT.STATE_CHANGED, state: CONNECTION_STATE.DISCONNECTED });
    expect(events[1]).toMatchObject({ type: AGENT_EVENT.ERROR });
    expect((events[1] as { message: string }).message).toContain('3');
    expect((events[1] as { message: string }).message).toContain('panic: algo');
    expect(bridge.running).toBe(false);
    expect(bridge.send({ type: 'listAgents' })).toBe(false);
  });

  it('falha ao iniciar (ENOENT) também vira Disconnected, uma vez só', () => {
    const { proc, events } = start();
    proc.error(new Error('spawn dbml ENOENT'));
    proc.end(null);
    expect(events.map((e) => e.type)).toEqual([AGENT_EVENT.STATE_CHANGED, AGENT_EVENT.ERROR]);
    expect((events[1] as { message: string }).message).toContain('ENOENT');
  });
});

describe('AcpBridge: encerramento', () => {
  it('dispose pede o encerramento, fecha o stdin e mata o processo que não sair no prazo', () => {
    vi.useFakeTimers();
    const { proc, bridge, events } = start();
    bridge.dispose();
    expect(proc.lines).toEqual([{ type: 'disconnect' }]);
    expect(proc.inputEnded).toBe(true);
    expect(proc.killed).toBe(false);
    vi.advanceTimersByTime(AGENT_BRIDGE.KILL_GRACE_MS);
    expect(proc.killed).toBe(true);
    // O fim causado pelo dispose não é "inesperado": a view não mostra erro.
    proc.end(null);
    expect(events).toEqual([]);
  });

  it('dispose não mata um processo que já saiu e é idempotente', () => {
    vi.useFakeTimers();
    const { proc, bridge } = start();
    bridge.dispose();
    bridge.dispose();
    proc.end(0);
    vi.advanceTimersByTime(AGENT_BRIDGE.KILL_GRACE_MS * 2);
    expect(proc.killed).toBe(false);
    expect(proc.written).toHaveLength(1);
  });

  it('depois do dispose nenhum comando é aceito', () => {
    const { bridge } = start();
    bridge.dispose();
    expect(bridge.send({ type: 'listAgents' })).toBe(false);
  });
});

describe('AcpBridge: arquivos do agente pelo buffer da extensão', () => {
  const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

  it('fsRead responde com o buffer aberto ou null quando o arquivo está fechado', async () => {
    const { proc } = start({ read: async (path) => (path === '/ws/a.dbml' ? 'buffer' : null) });
    proc.stdout('{"type":"fsRead","id":1,"path":"/ws/a.dbml"}\n{"type":"fsRead","id":2,"path":"/ws/b.dbml"}\n');
    await flush();
    expect(proc.lines).toEqual([
      { type: BRIDGE_FS.READ_RESULT, id: 1, content: 'buffer' },
      { type: BRIDGE_FS.READ_RESULT, id: 2, content: null },
    ]);
  });

  it('fsWrite chama a gravação da extensão e devolve se foi tratada', async () => {
    const write = vi.fn(async () => true);
    const { proc, events } = start({ write });
    proc.stdout('{"type":"fsWrite","id":7,"path":"/ws/a.dbml","content":"novo"}\n');
    await flush();
    expect(write).toHaveBeenCalledWith('/ws/a.dbml', 'novo');
    expect(proc.lines).toEqual([{ type: BRIDGE_FS.WRITE_RESULT, id: 7, handled: true }]);
    expect(events).toEqual([]);
  });

  it('erro na gravação volta ao agente como erro, sem derrubar o host', async () => {
    const { proc } = start({
      write: async () => {
        throw new Error('recusado');
      },
    });
    proc.stdout('{"type":"fsWrite","id":8,"path":"/ws/a.dbml","content":"x"}\n');
    await flush();
    expect(proc.lines).toEqual([{ type: BRIDGE_FS.WRITE_RESULT, id: 8, handled: false, error: 'recusado' }]);
  });
});
