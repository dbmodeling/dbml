// @vitest-environment jsdom
/**
 * Caracterização do painel ACP: fixa o DOM renderizado, os comandos enviados ao host e o que vai
 * para o localStorage, para que a divisão em controller/store/renderer/view não mude nada.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AgentPanelController, type AgentPanelHost } from '../src/agent-panel';
import type { AgentCommand, AgentEvent } from '../src/acp-protocol';
import { ACP_SESSIONS_STORAGE_KEY, ACP_STORAGE_KEY } from '../src/constants';

const FIXED_NOW = 1_700_000_000_000;

function setup() {
  const sent: AgentCommand[] = [];
  let closed = 0;
  const host: AgentPanelHost = {
    sendCommand: (c) => sent.push(JSON.parse(JSON.stringify(c))),
    getSchemaContext: () => ({ dbmlPath: 'schema.dbml', selectedTable: 'users' }),
    onClose: () => {
      closed += 1;
    },
  };
  const el = document.createElement('div');
  document.body.appendChild(el);
  const panel = new AgentPanelController(host);
  panel.mount(el);
  return { panel, el, sent, closedCount: () => closed };
}

function click(el: HTMLElement, selector: string) {
  const btn = el.querySelector<HTMLElement>(selector);
  if (!btn) throw new Error(`missing ${selector}`);
  btn.click();
}

describe('AgentPanelController (caracterização)', () => {
  beforeEach(() => {
    window.localStorage.clear();
    document.body.innerHTML = '';
    vi.spyOn(Date, 'now').mockReturnValue(FIXED_NOW);
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('fechado fica oculto e abrir lista agentes', () => {
    const { panel, el, sent } = setup();
    expect(el.id).toBe('acp-panel');
    expect(el.style.display).toBe('none');
    panel.toggle();
    expect(sent).toEqual([{ type: 'listAgents' }]);
    expect(el.style.cssText).toMatchSnapshot();
    expect(el.innerHTML).toMatchSnapshot();
  });

  it('config custom, conexão, transcript, markdown, permissões e seletores', () => {
    const { panel, el, sent } = setup();
    panel.toggle();
    click(el, '[data-acp-act="toggle-config"]');
    expect(el.innerHTML).toMatchSnapshot('config');
    el.querySelector<HTMLInputElement>('[data-acp-cmd]')!.value = 'my-agent';
    el.querySelector<HTMLInputElement>('[data-acp-args]')!.value = ' --acp  -v ';
    click(el, '[data-acp-act="save-connect"]');
    expect(window.localStorage.getItem(ACP_STORAGE_KEY)).toMatchSnapshot('stored-profile');

    const events: AgentEvent[] = [
      { type: 'stateChanged', state: 'ready', sessionId: 's1', agentName: 'My Agent' },
      { type: 'modesUpdated', currentModeId: 'ask', modes: [{ id: 'ask', name: 'Ask' }, { id: 'code', name: 'Code' }] },
      {
        type: 'configOptionsUpdated',
        options: [
          { id: 'model', name: 'Model', currentValue: 'm1', choices: [{ value: 'm1', name: 'Model One' }, { value: 'm2', name: 'Model <Two>' }] },
          { id: 'm', name: 'Mode', category: 'mode', currentValue: 'x', choices: [{ value: 'x', name: 'X' }] },
        ],
      },
    ];
    events.forEach((e) => panel.handleEvent(e));
    expect(el.innerHTML).toMatchSnapshot('connected-empty');

    el.querySelector<HTMLInputElement>('[data-acp-prompt]')!.value = 'Hello <b>world</b>\nsecond';
    click(el, '[data-acp-act="send"]');

    const md = [
      '# Title <script>alert(1)</script>',
      '',
      '- item **bold** and `code` and *em*',
      '* [link](javascript:alert(1)) "quoted" & more',
      '---',
      '```',
      '<img src=x onerror=alert(1)>',
      '```',
      'plain <a href="x">a</a>',
      '```',
      'unterminated "code"',
    ].join('\n');
    const more: AgentEvent[] = [
      { type: 'thoughtDelta', text: 'thinking <i>' },
      { type: 'textDelta', text: md },
      { type: 'toolCallUpdated', toolCallId: 't1', title: 'edit <file>', status: '' },
      { type: 'permissionRequested', requestId: 'r"1', title: 'Write <file>', options: [{ optionId: 'o1', name: 'Allow', kind: 'allow_once' }] },
      { type: 'error', message: 'ACP protocol error: Internal error: bad `thing` <x>: {"a":1}' },
    ];
    more.forEach((e) => panel.handleEvent(e));
    expect(el.innerHTML).toMatchSnapshot('transcript');

    click(el, '[data-acp-open-picker="__mode__"]');
    expect(el.innerHTML).toMatchSnapshot('mode-picker');
    const search = el.querySelector<HTMLInputElement>('[data-acp-picker-search]')!;
    search.value = 'co';
    search.dispatchEvent(new Event('input'));
    expect(el.innerHTML).toMatchSnapshot('mode-picker-filtered');
    click(el, '[data-acp-pick-val="code"]');

    click(el, '[data-acp-open-picker="model"]');
    expect(el.innerHTML).toMatchSnapshot('model-picker');
    click(el, '[data-acp-pick-val="m2"]');

    click(el, '[data-acp-perm][data-acp-opt]');
    panel.handleEvent({ type: 'permissionRequested', requestId: 'r2', title: 'Other', options: [] });
    click(el, '[data-acp-perm="r2"][data-acp-deny]');

    panel.handleEvent({ type: 'stateChanged', state: 'busy' });
    expect(el.innerHTML).toMatchSnapshot('busy');
    click(el, '[data-acp-act="cancel"]');
    panel.handleEvent({ type: 'turnCompleted', stopReason: 'end_turn' });
    expect(window.localStorage.getItem(ACP_SESSIONS_STORAGE_KEY)).toMatchSnapshot('sessions');

    click(el, '[data-acp-act="toggle-sessions"]');
    expect(el.innerHTML).toMatchSnapshot('sessions-drawer');
    click(el, '[data-acp-act="disconnect"]');

    expect(sent).toMatchSnapshot('commands');
  });

  it('quick prompts, instalação com progresso, retomar e apagar sessão, fechar', () => {
    const { panel, el, sent, closedCount } = setup();
    panel.toggle();
    click(el, '[data-acp-agent="gemini"]');
    expect(panel.state.installProgress?.stage).toBe('Preparing download…');
    panel.handleEvent({ type: 'installProgress', agentId: 'gemini', label: 'Gemini CLI', stage: 'Downloading', downloadedBytes: 1048576, totalBytes: 4194304 });
    expect(el.innerHTML).toMatchSnapshot('progress-total');
    panel.handleEvent({ type: 'installProgress', agentId: 'gemini', label: 'Gemini CLI', stage: 'Downloading', downloadedBytes: 2097152 });
    expect(el.innerHTML).toMatchSnapshot('progress-partial');
    panel.handleEvent({ type: 'stateChanged', state: 'ready', agentName: 'Gemini CLI' });
    click(el, '[data-acp-quick="1"]');
    panel.handleEvent({ type: 'turnCompleted', stopReason: 'end_turn' });

    panel.handleEvent({ type: 'agentsUpdated', agents: [{ id: 'z', label: 'Zed <Agent>', command: 'z', args: ['a'], installed: true }] });
    click(el, '[data-acp-act="toggle-menu"]');
    expect(el.innerHTML).toMatchSnapshot('agent-menu');
    click(el, '[data-acp-agent="z"]');

    click(el, '[data-acp-act="toggle-sessions"]');
    expect(el.innerHTML).toMatchSnapshot('sessions');
    const firstId = panel.savedSessions[panel.savedSessions.length - 1].id;
    click(el, `[data-acp-resume="${firstId}"]`);
    click(el, '[data-acp-act="toggle-sessions"]');
    click(el, `[data-acp-del-session="${firstId}"]`);
    expect(panel.savedSessions.map((s) => s.id)).toMatchSnapshot('remaining');

    const prompt = el.querySelector<HTMLInputElement>('[data-acp-prompt]')!;
    prompt.value = 'via enter';
    prompt.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));

    click(el, '[data-acp-act="close"]');
    expect(el.style.display).toBe('none');
    expect(closedCount()).toBe(1);
    expect(sent).toMatchSnapshot('commands');
  });

  it('lista só instalados, busca no catálogo, atualiza e mantém o foco da busca', () => {
    const { panel, el, sent } = setup();
    panel.toggle();
    const agents = [
      { id: 'codex-acp', label: 'Codex', command: 'npx', args: [], installed: true },
      { id: 'pi-acp', label: 'pi ACP', command: 'npx', args: [], installed: false },
    ];
    const ids = () => [...el.querySelectorAll<HTMLElement>('[data-acp-agent]')].map((b) => b.dataset.acpAgent);
    const refresh = () => el.querySelector<HTMLButtonElement>('[data-acp-act="refresh-agents"]')!;
    expect(refresh().disabled).toBe(true);
    expect(document.activeElement).toBe(el.querySelector('[data-acp-agent-search]'));
    panel.handleEvent({ type: 'agentsUpdated', agents });
    expect(ids()).toEqual(['codex-acp']);
    expect(refresh().disabled).toBe(false);

    click(el, '[data-acp-act="toggle-all-agents"]');
    expect(ids()).toEqual(['codex-acp', 'pi-acp']);
    panel.toggle();
    panel.toggle();
    panel.handleEvent({ type: 'agentsUpdated', agents });
    expect(ids()).toEqual(['codex-acp']);
    click(el, '[data-acp-act="toggle-all-agents"]');
    click(el, '[data-acp-act="toggle-all-agents"]');

    const search = () => el.querySelector<HTMLInputElement>('[data-acp-agent-search]')!;
    search().focus();
    search().value = 'PI';
    search().dispatchEvent(new Event('input'));
    expect(ids()).toEqual(['pi-acp']);
    refresh().click();
    expect(sent.filter((c) => c.type === 'listAgents')).toHaveLength(3);
    search().focus();
    panel.handleEvent({ type: 'agentsUpdated', agents });
    expect(document.activeElement).toBe(search());

    search().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    expect(sent.at(-1)).toMatchObject({ type: 'installAndConnect', agent: { id: 'pi-acp' } });
  });

  it('conecta com o env do registry (agente que só fala ACP com variável de ambiente)', () => {
    const { panel, el, sent } = setup();
    panel.toggle();
    panel.handleEvent({
      type: 'agentsUpdated',
      agents: [{ id: 'vt', label: 'VT Code', command: 'vtcode', args: ['acp'], installed: true, env: { VT_ACP_ENABLED: '1' } }],
    });
    click(el, '[data-acp-agent="vt"]');
    expect(sent.at(-1)).toMatchObject({ type: 'connect', profile: { command: 'vtcode', env: { VT_ACP_ENABLED: '1' } } });
  });

  it('erro de programa ausente oferece copiar o comando e tentar de novo', () => {
    const { panel, el, sent } = setup();
    panel.toggle();
    click(el, '[data-acp-agent="pi-acp"]');
    panel.handleEvent({ type: 'stateChanged', state: 'connecting' });
    panel.handleEvent({ type: 'error', message: 'pi not found. Run `npm install -g pi` first.' });
    panel.handleEvent({ type: 'stateChanged', state: 'disconnected' });
    expect(el.textContent).toContain('Installation required');
    expect(el.querySelector<HTMLElement>('[data-acp-copy]')!.dataset.acpCopy).toBe('npm install -g pi');
    click(el, '[data-acp-act="retry"]');
    // repete a última ação (instalar e conectar): o servidor confere o PATH de novo
    expect(sent.at(-1)).toMatchObject({ type: 'installAndConnect', agent: { id: 'pi-acp' } });
    expect(el.textContent).not.toContain('Installation required');
  });

  it('Try again depois de instalação que falhou instala de novo', () => {
    const { panel, el, sent } = setup();
    panel.toggle();
    click(el, '[data-acp-agent="gemini"]');
    expect(sent.at(-1)).toMatchObject({ type: 'installAndConnect', agent: { id: 'gemini' } });
    panel.handleEvent({ type: 'error', message: 'download failed' });
    expect(panel.state.installProgress).toBeUndefined();
    click(el, '[data-acp-act="retry"]');
    expect(sent.at(-1)).toMatchObject({ type: 'installAndConnect', agent: { id: 'gemini' } });
    expect(panel.state.installProgress?.stage).toBe('Preparing download…');
  });

  it('Stop aparece durante a instalação e cancela o download', () => {
    const { panel, el, sent } = setup();
    panel.toggle();
    expect(el.querySelector('[data-acp-act="disconnect"]')).toBeNull();
    click(el, '[data-acp-agent="gemini"]');
    click(el, '[data-acp-act="disconnect"]');
    expect(sent.at(-1)).toEqual({ type: 'disconnect' });
  });

  it('carrega perfil e sessões persistidos', () => {
    window.localStorage.setItem(ACP_STORAGE_KEY, JSON.stringify({ command: 'c', args: 'x y', label: 5 }));
    window.localStorage.setItem(
      ACP_SESSIONS_STORAGE_KEY,
      JSON.stringify([
        { id: 'a', title: 'A', profile: { label: '', command: 'c', args: [] }, updatedAt: 1, messages: [] },
        { id: 'b', title: 'B', profile: { label: 'L', command: 'c', args: [] }, updatedAt: 9, messages: [] },
        { id: 3, title: 'bad' },
      ])
    );
    const { panel, el } = setup();
    expect(panel.savedSessions.map((s) => s.id)).toEqual(['b', 'a']);
    panel.toggle();
    click(el, '[data-acp-act="toggle-config"]');
    expect(el.innerHTML).toMatchSnapshot();
  });
});

describe('AgentPanelController: um turno por vez', () => {
  beforeEach(() => {
    window.localStorage.clear();
    document.body.innerHTML = '';
  });

  function busyPanel() {
    const ctx = setup();
    ctx.panel.toggle();
    ctx.panel.handleEvent({ type: 'stateChanged', state: 'ready' });
    ctx.panel.handleEvent({ type: 'stateChanged', state: 'busy' });
    ctx.sent.length = 0;
    return ctx;
  }

  it('Enter em Busy não envia e mantém o texto digitado', () => {
    const { el, sent, panel } = busyPanel();
    const input = el.querySelector<HTMLInputElement>('[data-acp-prompt]')!;
    input.value = 'segundo prompt';
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(sent).toEqual([]);
    expect(input.value).toBe('segundo prompt');
    expect(panel.state.messages).toEqual([]);
  });

  it('sendPrompt e quick prompt em Busy são ignorados', () => {
    const { panel, sent } = busyPanel();
    panel.sendPrompt('outra coisa');
    panel.quickPrompt(0);
    expect(sent).toEqual([]);
  });

  it('volta a enviar quando o turno termina', () => {
    const { panel, sent } = busyPanel();
    panel.handleEvent({ type: 'turnCompleted', stopReason: 'end_turn' });
    panel.handleEvent({ type: 'stateChanged', state: 'ready' });
    panel.sendPrompt('agora sim');
    expect(sent).toMatchObject([{ type: 'sendPrompt', text: 'agora sim' }]);
  });

  it('Deny responde com a opção de rejeição oferecida, não com cancelamento', () => {
    const { panel, el, sent } = setup();
    panel.toggle();
    sent.length = 0;
    const options = [
      { optionId: 'ok', name: 'Allow', kind: 'allow_once' },
      { optionId: 'never', name: 'Reject always', kind: 'reject_always' },
      { optionId: 'no', name: 'Reject', kind: 'reject_once' },
    ];
    panel.handleEvent({ type: 'permissionRequested', requestId: 'p1', title: 'Write x', options });
    click(el, '[data-acp-perm="p1"][data-acp-deny]');
    panel.handleEvent({ type: 'permissionRequested', requestId: 'p2', title: 'Write y', options: options.slice(0, 2) });
    click(el, '[data-acp-perm="p2"][data-acp-deny]');
    expect(sent).toEqual([
      { type: 'resolvePermission', requestId: 'p1', decision: { outcome: 'selected', optionId: 'no' } },
      { type: 'resolvePermission', requestId: 'p2', decision: { outcome: 'selected', optionId: 'never' } },
    ]);
  });

  it('aviso da busca de agentes aparece na lista e some quando a busca volta sem ele', () => {
    const { panel, el } = setup();
    panel.toggle();
    const agent = { id: 'a', label: 'A', command: 'a', args: [], installed: true, source: 'zed' };
    panel.handleEvent({ type: 'agentsUpdated', agents: [agent], warnings: ['Não foi possível ler <settings.json>'] });
    const alert = el.querySelector('[role="alert"]');
    expect(alert?.textContent).toBe('Não foi possível ler <settings.json>');
    expect(alert?.querySelector('settings\\.json')).toBeNull();

    panel.handleEvent({ type: 'agentsUpdated', agents: [agent] });
    expect(el.querySelector('[role="alert"]')).toBeNull();
  });

  it('Cancel tira da tela os pedidos de permissão pendentes', () => {
    const { panel, el } = busyPanel();
    panel.handleEvent({ type: 'permissionRequested', requestId: 'perm-1', title: 'Write x', options: [] });
    expect(el.querySelector('[data-acp-perm="perm-1"]')).not.toBeNull();
    panel.cancel();
    expect(el.querySelector('[data-acp-perm="perm-1"]')).toBeNull();
  });

  it('card de login: um botão por método, o clique autentica e some até a falha repetir', () => {
    const { panel, el, sent } = setup();
    panel.toggle();
    sent.length = 0;
    const methods = [
      { id: 'oauth', name: 'Log in with Google' },
      { id: 'key', name: 'Use API key' },
    ];
    panel.handleEvent({ type: 'authRequired', methods });
    expect(el.querySelectorAll('[data-acp-auth]')).toHaveLength(2);

    click(el, '[data-acp-auth="key"]');
    expect(sent).toEqual([{ type: 'authenticate', methodId: 'key' }]);
    expect(el.querySelector('[data-acp-auth]')).toBeNull();

    // a ação da paleta usa o primeiro método
    panel.handleEvent({ type: 'authRequired', methods });
    panel.authenticate();
    expect(sent[1]).toEqual({ type: 'authenticate', methodId: 'oauth' });
    panel.authenticate();
    expect(sent).toHaveLength(2);
  });

  function setScroll(node: HTMLElement, scrollHeight: number, clientHeight: number, scrollTop: number) {
    Object.defineProperty(node, 'scrollHeight', { configurable: true, get: () => scrollHeight });
    Object.defineProperty(node, 'clientHeight', { configurable: true, get: () => clientHeight });
    Object.defineProperty(node, 'scrollTop', { configurable: true, writable: true, value: scrollTop });
  }

  function stream(panel: AgentPanelController, parts = 10) {
    for (let i = 0; i < parts; i += 1) panel.handleEvent({ type: 'textDelta', text: `parte ${i} ` });
  }

  it('streaming mantém o nó, o valor e o foco do composer', () => {
    const { el, panel } = busyPanel();
    const input = el.querySelector<HTMLInputElement>('[data-acp-prompt]')!;
    input.value = 'rascunho';
    input.focus();
    input.setSelectionRange(3, 5);
    stream(panel);
    expect(el.querySelector('[data-acp-prompt]')).toBe(input);
    expect(input.value).toBe('rascunho');
    expect(document.activeElement).toBe(input);
    expect([input.selectionStart, input.selectionEnd]).toEqual([3, 5]);
    expect(el.querySelector('[data-acp-transcript]')!.textContent).toContain('parte 9');
  });

  it('o fim do turno (redesenho completo) preserva o rascunho do composer', () => {
    const { el, panel } = busyPanel();
    const input = el.querySelector<HTMLInputElement>('[data-acp-prompt]')!;
    input.value = 'rascunho';
    input.focus();
    panel.handleEvent({ type: 'turnCompleted', stopReason: 'end_turn' });
    panel.handleEvent({ type: 'stateChanged', state: 'ready' });
    const fresh = el.querySelector<HTMLInputElement>('[data-acp-prompt]')!;
    expect(fresh.value).toBe('rascunho');
    expect(document.activeElement).toBe(fresh);
  });

  it('transcript no fim continua no fim durante o streaming', () => {
    const { el, panel } = busyPanel();
    const transcript = el.querySelector<HTMLElement>('[data-acp-transcript]')!;
    setScroll(transcript, 1000, 200, 800);
    stream(panel, 1);
    expect(transcript.scrollTop).toBe(1000);
  });

  it('transcript rolado para cima não muda durante o streaming', () => {
    const { el, panel } = busyPanel();
    const transcript = el.querySelector<HTMLElement>('[data-acp-transcript]')!;
    setScroll(transcript, 1000, 200, 100);
    stream(panel);
    expect(transcript.scrollTop).toBe(100);
  });

  it('o fim do turno limpa pedidos de permissão que sobraram', () => {
    const { panel, el } = busyPanel();
    panel.handleEvent({ type: 'permissionRequested', requestId: 'perm-2', title: 'Write y', options: [] });
    panel.handleEvent({ type: 'turnCompleted', stopReason: 'cancelled' });
    expect(el.querySelector('[data-acp-perm="perm-2"]')).toBeNull();
  });

  it('mostra o plano com o status de cada entrada, as sugestões de comando e o diff da ferramenta', () => {
    const { panel, el } = busyPanel();
    panel.handleEvent({
      type: 'plan',
      entries: [
        { content: 'Ler schema', status: 'completed' },
        { content: 'Criar orders', status: 'in_progress' },
        { content: 'Revisar FKs', status: 'pending' },
      ],
    });
    const entries = [...el.querySelectorAll('[data-acp-plan-entry]')];
    expect(entries.map((e) => e.getAttribute('data-acp-plan-entry'))).toEqual(['completed', 'in_progress', 'pending']);
    expect(entries[1].textContent).toContain('Criar orders');

    expect(el.querySelector('datalist')).toBeNull();
    panel.handleEvent({ type: 'commands', list: [{ name: 'review', description: 'Revisa <schema>' }] });
    const option = el.querySelector<HTMLOptionElement>('datalist option');
    expect(option?.value).toBe('/review');
    expect(option?.textContent).toBe('Revisa <schema>');
    expect(el.querySelector('[data-acp-prompt]')?.getAttribute('list')).toBe(el.querySelector('datalist')?.id);

    panel.handleEvent({
      type: 'toolCallUpdated',
      toolCallId: 'tc-9',
      title: 'Edit schema.dbml',
      status: 'completed',
      diffs: [{ path: '/w/schema.dbml', oldText: 'a\nb', newText: 'a\nc\nd' }],
    });
    expect(el.querySelector('[data-acp-diff]')?.textContent).toBe('schema.dbml +2 -1');
  });
});

describe('AgentPanelController: retomar sessão', () => {
  const NOTICE_SELECTOR = '[data-acp-notice]';
  const savedSession = (extra: object = {}) => ({
    id: 'thread-1',
    title: 'Antiga',
    profile: { id: 'claude-agent', label: 'Claude', command: 'claude-code-acp', args: [] },
    updatedAt: 5,
    messages: [{ role: 'user', text: 'crie users' }],
    ...extra,
  });
  const storedSessions = () => JSON.parse(window.localStorage.getItem(ACP_SESSIONS_STORAGE_KEY) ?? '[]');

  beforeEach(() => {
    window.localStorage.clear();
    document.body.innerHTML = '';
  });

  it('pede a retomada com o id de sessão salvo e repete ao tentar de novo', () => {
    window.localStorage.setItem(ACP_SESSIONS_STORAGE_KEY, JSON.stringify([savedSession({ agentSessionId: 'sess-9' })]));
    const { panel, sent } = setup();
    panel.resumeSession('thread-1');
    expect(sent.at(-1)).toMatchObject({ type: 'connect', resumeSessionId: 'sess-9' });
    panel.handleEvent({ type: 'error', message: 'falhou' });
    panel.retry();
    expect(sent.at(-1)).toMatchObject({ type: 'connect', resumeSessionId: 'sess-9' });
  });

  it('histórico antigo, sem id de sessão, abre uma conexão comum', () => {
    window.localStorage.setItem(ACP_SESSIONS_STORAGE_KEY, JSON.stringify([savedSession()]));
    const { panel, sent } = setup();
    panel.resumeSession('thread-1');
    expect(sent.at(-1)).toEqual({ type: 'connect', profile: savedSession().profile });
  });

  it('guarda o id da sessão viva e o id do agente quando a sessão fica pronta', () => {
    const { panel } = setup();
    panel.toggle();
    panel.handleEvent({
      type: 'agentsUpdated',
      agents: [{ id: 'gemini', label: 'Gemini CLI', command: 'gemini', args: [], installed: true }],
    });
    panel.pickAgent('gemini');
    panel.handleEvent({ type: 'stateChanged', state: 'ready', sessionId: 'sess-1' });
    expect(storedSessions()[0]).toMatchObject({ agentSessionId: 'sess-1', agentId: 'gemini' });

    // O agente abriu outra sessão no lugar da salva: o histórico passa a guardar o id novo.
    panel.handleEvent({ type: 'stateChanged', state: 'ready', sessionId: 'sess-2' });
    expect(storedSessions()[0].agentSessionId).toBe('sess-2');
  });

  it('mostra o aviso quando o agente não retoma e não o salva no histórico', () => {
    window.localStorage.setItem(ACP_SESSIONS_STORAGE_KEY, JSON.stringify([savedSession({ agentSessionId: 'sess-9' })]));
    const { panel, el } = setup();
    panel.toggle();
    panel.resumeSession('thread-1');
    panel.handleEvent({ type: 'contextNotRestored' });
    panel.handleEvent({ type: 'stateChanged', state: 'ready', sessionId: 'sess-new' });

    const notice = el.querySelector(NOTICE_SELECTOR);
    expect(notice?.textContent).toContain('não retomou o contexto');
    expect(storedSessions()[0].messages).toEqual([{ role: 'user', text: 'crie users' }]);
    expect(storedSessions()[0].agentSessionId).toBe('sess-new');
  });
});
