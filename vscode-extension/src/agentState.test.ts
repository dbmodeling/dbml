import { describe, expect, it } from 'vitest';
import {
  AGENT_EVENT,
  AGENT_VIEW_COMMAND,
  AGENT_HOST_STATUS,
  CHAT_ROLE,
  CONNECTION_STATE,
  NOTICE,
  applyAgentAction,
  createAgentViewState,
  denyDecision,
  diffLineCounts,
  parseAgentViewMessage,
  type AgentAction,
} from '../shared/agent.js';

const run = (...actions: AgentAction[]) => {
  const state = createAgentViewState();
  for (const action of actions) applyAgentAction(state, action);
  return state;
};

describe('redutor do agente (compartilhado entre host e view)', () => {
  it('junta os deltas de texto numa mensagem e abre outra depois de um prompt', () => {
    const state = run(
      { type: 'userPrompt', text: 'oi' },
      { type: AGENT_EVENT.TEXT_DELTA, text: 'Olá, ' },
      { type: AGENT_EVENT.TEXT_DELTA, text: 'mundo' },
      { type: 'userPrompt', text: 'de novo' },
      { type: AGENT_EVENT.TEXT_DELTA, text: 'ok' }
    );
    expect(state.messages.map((m) => [m.role, m.text])).toEqual([
      [CHAT_ROLE.USER, 'oi'],
      [CHAT_ROLE.ASSISTANT, 'Olá, mundo'],
      [CHAT_ROLE.USER, 'de novo'],
      [CHAT_ROLE.ASSISTANT, 'ok'],
    ]);
  });

  it('plano e comandos `/` substituem a lista inteira', () => {
    const state = run(
      { type: AGENT_EVENT.PLAN, entries: [{ content: 'a', status: 'pending' }] },
      { type: AGENT_EVENT.PLAN, entries: [{ content: 'b', status: 'in_progress' }] },
      { type: AGENT_EVENT.COMMANDS, list: [{ name: 'review', description: 'Revisa' }] }
    );
    expect(state.plan).toEqual([{ content: 'b', status: 'in_progress' }]);
    expect(state.commands).toEqual([{ name: 'review', description: 'Revisa' }]);
  });

  it('chamada de ferramenta: atualiza a mesma entrada e guarda o diff sem apagá-lo numa atualização vazia', () => {
    const diff = { path: '/w/a.dbml', oldText: 'a\n', newText: 'a\nb\n' };
    const state = run(
      { type: AGENT_EVENT.TOOL_CALL_UPDATED, toolCallId: 't1', title: 'Edit', status: 'pending', diffs: [diff] },
      { type: AGENT_EVENT.TOOL_CALL_UPDATED, toolCallId: 't1', title: '', status: 'completed' }
    );
    expect(state.messages).toHaveLength(1);
    expect(state.messages[0]).toMatchObject({ role: CHAT_ROLE.TOOL, text: 'Edit', toolStatus: 'completed' });
    expect(state.toolDiffs.t1).toEqual([diff]);
    expect(diffLineCounts(diff)).toEqual({ added: 1, removed: 0 });
  });

  it('contexto não restaurado vira um aviso fora do transcript do agente', () => {
    const state = run({ type: AGENT_EVENT.CONTEXT_NOT_RESTORED });
    expect(state.messages).toEqual([{ role: CHAT_ROLE.NOTICE, text: NOTICE.CONTEXT_NOT_RESTORED }]);
  });

  it('permissão e autenticação ficam pendentes até o fim do turno ou da conexão', () => {
    const options = [{ optionId: 'ok', name: 'Permitir', kind: 'allow_once' }];
    let state = run(
      { type: AGENT_EVENT.PERMISSION_REQUESTED, requestId: 'perm-1', title: 'Gravar', options },
      { type: AGENT_EVENT.AUTH_REQUIRED, methods: [{ id: 'oauth', name: 'Entrar' }] }
    );
    expect(state.pendingPermissions).toHaveLength(1);
    expect(state.pendingAuth).toHaveLength(1);
    applyAgentAction(state, { type: AGENT_EVENT.TURN_COMPLETED, stopReason: 'end_turn' });
    expect(state.pendingPermissions).toEqual([]);
    applyAgentAction(state, { type: AGENT_EVENT.STATE_CHANGED, state: CONNECTION_STATE.READY });
    expect(state.pendingAuth).toEqual([]);
    state = run({ type: AGENT_EVENT.PLAN, entries: [{ content: 'a', status: 'pending' }] }, { type: AGENT_EVENT.STATE_CHANGED, state: CONNECTION_STATE.DISCONNECTED });
    expect(state.plan).toEqual([]);
  });

  it('erro entra no transcript e o status do host muda sem tocar na conversa', () => {
    const state = run({ type: AGENT_EVENT.ERROR, message: 'falhou' }, { type: 'hostStatus', status: AGENT_HOST_STATUS.UNTRUSTED });
    expect(state.messages).toEqual([{ role: CHAT_ROLE.ERROR, text: 'falhou' }]);
    expect(state.host).toBe(AGENT_HOST_STATUS.UNTRUSTED);
  });

  it('negar escolhe a rejeição oferecida; sem ela, cancela', () => {
    const option = (optionId: string, kind: string) => ({ optionId, name: optionId, kind });
    expect(denyDecision([option('a', 'allow_once'), option('r', 'reject_once')])).toEqual({ outcome: 'selected', optionId: 'r' });
    expect(denyDecision([option('a', 'allow_once')])).toEqual({ outcome: 'cancelled' });
  });
});

describe('mensagens da view para o host', () => {
  it('aceita só os comandos conhecidos, com os campos certos', () => {
    expect(parseAgentViewMessage({ command: AGENT_VIEW_COMMAND.CONNECT, agentId: 'codex' })).toEqual({ command: 'connect', agentId: 'codex' });
    expect(parseAgentViewMessage({ command: AGENT_VIEW_COMMAND.SEND_PROMPT, text: 'oi' })).toEqual({ command: 'sendPrompt', text: 'oi' });
    expect(
      parseAgentViewMessage({ command: AGENT_VIEW_COMMAND.RESOLVE_PERMISSION, requestId: 'p', decision: { outcome: 'selected', optionId: 'x' } })
    ).toEqual({ command: 'resolvePermission', requestId: 'p', decision: { outcome: 'selected', optionId: 'x' } });
  });

  it('recusa comando arbitrário, campos de tipo errado e lixo', () => {
    expect(parseAgentViewMessage({ command: 'connect', agentId: 1 })).toBeUndefined();
    expect(parseAgentViewMessage({ command: 'connect', profile: { command: 'calc.exe', args: [] } })).toBeUndefined();
    expect(parseAgentViewMessage({ command: 'spawn', file: 'calc.exe' })).toBeUndefined();
    expect(parseAgentViewMessage({ command: 'resolvePermission', requestId: 'p', decision: { outcome: 'x' } })).toBeUndefined();
    expect(parseAgentViewMessage('connect')).toBeUndefined();
    expect(parseAgentViewMessage(null)).toBeUndefined();
  });

  it('descarta campos extras: um connect carrega só o agentId', () => {
    expect(parseAgentViewMessage({ command: 'connect', agentId: 'codex', command2: 'x', args: ['--evil'] })).toEqual({
      command: 'connect',
      agentId: 'codex',
    });
  });
});
