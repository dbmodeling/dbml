import { describe, expect, it } from 'vitest';
import {
  AGENT_EVENT,
  AGENT_HOST_MESSAGE,
  AGENT_HOST_STATUS,
  AGENT_VIEW_COMMAND,
  CONNECTION_STATE,
  NOTICE,
  createAgentViewState,
  type AgentAction,
  type AgentViewState,
  type AgentViewToHost,
  type DiscoveredAgent,
} from '../shared/agent.js';
import { CLI_DOWNLOAD_URL } from '../shared/cli.js';
import { AGENT_ACTION, AGENT_ATTR } from './agent-constants.js';
import { AGENT_TEXT_EN, AGENT_TEXT_PT } from './agent-i18n.js';
import { AgentApp, type AgentWindow } from './agent.js';
import { FakeDocument, FakeElement } from './test/fakeDom.js';

const agent = (id: string, installed = true): DiscoveredAgent => ({ id, label: id.toUpperCase(), command: `${id}-bin`, args: [], installed, source: 'registry' });

function start(lang = 'en') {
  const doc = new FakeDocument();
  doc.documentElement.lang = lang;
  const root = doc.createElement('div');
  const posted: AgentViewToHost[] = [];
  let onMessage: (event: MessageEvent) => void = () => {};
  const win = { addEventListener: (_t: string, l: (event: MessageEvent) => void) => void (onMessage = l) } as unknown as AgentWindow;
  new AgentApp(root as unknown as HTMLElement, { postMessage: (m) => void posted.push(m) }, win).start();
  const send = (data: unknown) => onMessage({ data } as MessageEvent);
  const snapshot = (patch: Partial<AgentViewState>) =>
    send({ type: AGENT_HOST_MESSAGE.SNAPSHOT, state: { ...createAgentViewState(), ...patch } });
  const action = (a: AgentAction) => send({ type: AGENT_HOST_MESSAGE.ACTION, action: a });
  return { root: root as FakeElement, posted, snapshot, action };
}

const byAction = (root: FakeElement, name: string) => root.findAll((e) => e.getAttribute(AGENT_ATTR.ACTION) === name);
const textarea = (root: FakeElement) => root.findAll((e) => e.tag === 'textarea')[0] as unknown as { value: string; disabled: boolean };

describe('AgentApp', () => {
  it('avisa o host que está pronto', () => {
    expect(start().posted).toEqual([{ command: AGENT_VIEW_COMMAND.READY }]);
  });

  it('conectar manda só o id do agente escolhido, nunca um comando', () => {
    const app = start();
    app.snapshot({ agents: [agent('claude'), agent('codex')] });
    const picker = app.root.findAll((e) => e.tag === 'select')[0];
    (picker as unknown as { value: string }).value = 'codex';
    picker.dispatch('change');
    byAction(app.root, AGENT_ACTION.CONNECT)[0].dispatch('click');
    expect(app.posted.at(-1)).toEqual({ command: AGENT_VIEW_COMMAND.CONNECT, agentId: 'codex' });
  });

  it('workspace não confiável: explica a restrição e bloqueia conectar', () => {
    const app = start();
    app.snapshot({ host: AGENT_HOST_STATUS.UNTRUSTED, agents: [agent('claude')] });
    expect(app.root.textContent).toContain(AGENT_TEXT_EN.UNTRUSTED);
    expect((byAction(app.root, AGENT_ACTION.CONNECT)[0] as unknown as { disabled: boolean }).disabled).toBe(true);
  });

  it('sem o executável auxiliar: explica como obter', () => {
    const app = start('pt-BR');
    app.snapshot({ host: AGENT_HOST_STATUS.NO_BINARY });
    expect(app.root.textContent).toContain(AGENT_TEXT_PT.NO_BINARY);
  });

  it.each([
    ['pt-BR', AGENT_TEXT_PT],
    ['en', AGENT_TEXT_EN],
  ])('sem o executável auxiliar (%s): oferece o link da CLI avulsa', (lang, text) => {
    const app = start(lang);
    app.snapshot({ host: AGENT_HOST_STATUS.NO_BINARY });
    const link = app.root.findAll((e) => e.tag === 'a')[0];
    expect(link.getAttribute('href')).toBe(CLI_DOWNLOAD_URL);
    expect(link.textContent).toBe(text.DOWNLOAD_CLI);
  });

  it('com o executável presente não há link de download', () => {
    const app = start();
    app.snapshot({ host: AGENT_HOST_STATUS.OK });
    expect(app.root.findAll((e) => e.tag === 'a')).toHaveLength(0);
  });

  it('Disconnected depois de um erro oferece Tentar de novo', () => {
    const app = start();
    app.snapshot({ agents: [agent('claude')] });
    expect(byAction(app.root, AGENT_ACTION.CONNECT)[0].textContent).toBe(AGENT_TEXT_EN.CONNECT);
    app.action({ type: AGENT_EVENT.ERROR, message: 'o processo caiu' });
    expect(byAction(app.root, AGENT_ACTION.CONNECT)[0].textContent).toBe(AGENT_TEXT_EN.RETRY);
    expect(app.root.textContent).toContain('o processo caiu');
  });

  it('plano, diff resumido e aviso de contexto não restaurado aparecem no painel', () => {
    const app = start();
    app.snapshot({ connection: CONNECTION_STATE.READY });
    app.action({ type: AGENT_EVENT.PLAN, entries: [{ content: 'Criar tabela orders', status: 'in_progress' }] });
    app.action({
      type: AGENT_EVENT.TOOL_CALL_UPDATED,
      toolCallId: 't1',
      title: 'Edit schema.dbml',
      status: 'completed',
      diffs: [{ path: '/w/schema.dbml', oldText: 'a\n', newText: 'a\nb\nc\n' }],
    });
    app.action({ type: AGENT_EVENT.CONTEXT_NOT_RESTORED });
    const text = app.root.textContent;
    expect(text).toContain('Criar tabela orders');
    expect(text).toContain(AGENT_TEXT_EN.diffSummary('schema.dbml', 2, 0));
    expect(text).toContain(AGENT_TEXT_EN.CONTEXT_NOT_RESTORED);
    expect(NOTICE.CONTEXT_NOT_RESTORED).toBe('contextNotRestored');
  });

  it('permissão: cada opção e Negar viram resolvePermission', () => {
    const app = start();
    const options = [
      { optionId: 'allow', name: 'Permitir', kind: 'allow_once' },
      { optionId: 'no', name: 'Recusar', kind: 'reject_once' },
    ];
    app.snapshot({ connection: CONNECTION_STATE.BUSY });
    app.action({ type: AGENT_EVENT.PERMISSION_REQUESTED, requestId: 'perm-1', title: 'Gravar', options });
    byAction(app.root, AGENT_ACTION.PERMISSION)[0].dispatch('click');
    byAction(app.root, AGENT_ACTION.DENY)[0].dispatch('click');
    expect(app.posted.slice(-2)).toEqual([
      { command: AGENT_VIEW_COMMAND.RESOLVE_PERMISSION, requestId: 'perm-1', decision: { outcome: 'selected', optionId: 'allow' } },
      { command: AGENT_VIEW_COMMAND.RESOLVE_PERMISSION, requestId: 'perm-1', decision: { outcome: 'selected', optionId: 'no' } },
    ]);
  });

  it('autenticação: um botão por método, que manda authenticate', () => {
    const app = start();
    app.action({ type: AGENT_EVENT.AUTH_REQUIRED, methods: [{ id: 'oauth', name: 'Entrar com navegador' }] });
    const [login] = byAction(app.root, AGENT_ACTION.AUTHENTICATE);
    expect(login.textContent).toBe('Entrar com navegador');
    login.dispatch('click');
    expect(app.posted.at(-1)).toEqual({ command: AGENT_VIEW_COMMAND.AUTHENTICATE, methodId: 'oauth' });
  });

  it('enviar: Enter manda o prompt, limpa o campo e só vale com o agente pronto', () => {
    const app = start();
    app.snapshot({ connection: CONNECTION_STATE.READY });
    const input = textarea(app.root);
    input.value = '  crie a tabela orders  ';
    (input as unknown as FakeElement).dispatch('keydown', { key: 'Enter', shiftKey: false });
    expect(app.posted.at(-1)).toEqual({ command: AGENT_VIEW_COMMAND.SEND_PROMPT, text: 'crie a tabela orders' });
    expect(input.value).toBe('');

    const before = app.posted.length;
    app.snapshot({ connection: CONNECTION_STATE.DISCONNECTED });
    input.value = 'oi';
    (input as unknown as FakeElement).dispatch('keydown', { key: 'Enter', shiftKey: false });
    expect(app.posted).toHaveLength(before);
  });

  it('cancelar só vale durante o turno', () => {
    const app = start();
    app.snapshot({ connection: CONNECTION_STATE.BUSY });
    const [cancel] = byAction(app.root, AGENT_ACTION.CANCEL);
    expect((cancel as unknown as { disabled: boolean }).disabled).toBe(false);
    cancel.dispatch('click');
    expect(app.posted.at(-1)).toEqual({ command: AGENT_VIEW_COMMAND.CANCEL_TURN });
  });

  it('comandos `/` do agente aparecem como sugestões ao digitar', () => {
    const app = start();
    app.snapshot({ connection: CONNECTION_STATE.READY });
    app.action({ type: AGENT_EVENT.COMMANDS, list: [{ name: 'review', description: 'Revisa' }, { name: 'plan', description: 'Planeja' }] });
    const input = textarea(app.root);
    input.value = '/re';
    (input as unknown as FakeElement).dispatch('input');
    const suggestions = app.root.findAll((e) => e.getAttribute(AGENT_ATTR.COMMAND_NAME) !== null);
    expect(suggestions.map((s) => s.getAttribute(AGENT_ATTR.COMMAND_NAME))).toEqual(['review']);
    suggestions[0].dispatch('click');
    expect(input.value).toBe('/review ');
  });

  it('o idioma do webview escolhe os textos', () => {
    expect(start('pt-BR').root.textContent).toContain(AGENT_TEXT_PT.STATE_DISCONNECTED);
    expect(start('fr').root.textContent).toContain(AGENT_TEXT_EN.STATE_DISCONNECTED);
  });
});
