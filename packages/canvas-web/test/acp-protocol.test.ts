import { describe, expect, it } from 'vitest';
import { ACP_TEXT } from '../src/constants';
import { applyAcpEvent, createAcpPanelState, diffLineCounts, parseAgentProfile } from '../src/acp-protocol';

describe('acp-protocol state reducer', () => {
  it('merges streamed assistant text deltas and updates tool calls', () => {
    const panel = createAcpPanelState();
    applyAcpEvent(panel, {
      type: 'stateChanged',
      state: 'ready',
      sessionId: 'sess-1',
      agentName: 'Claude',
    });
    applyAcpEvent(panel, { type: 'textDelta', text: 'Adding ' });
    applyAcpEvent(panel, { type: 'textDelta', text: 'orders table.' });
    applyAcpEvent(panel, {
      type: 'toolCallUpdated',
      toolCallId: 'tc-1',
      title: 'Write schema.dbml',
      status: 'in_progress',
    });
    applyAcpEvent(panel, {
      type: 'toolCallUpdated',
      toolCallId: 'tc-1',
      title: '',
      status: 'completed',
    });

    expect(panel.state).toBe('ready');
    expect(panel.agentName).toBe('Claude');
    expect(panel.messages).toHaveLength(2);
    expect(panel.messages[0]).toEqual({ role: 'assistant', text: 'Adding orders table.' });
    expect(panel.messages[1]).toEqual({
      role: 'tool',
      text: 'Write schema.dbml',
      toolCallId: 'tc-1',
      toolStatus: 'completed',
    });
  });

  it('tracks and clears permission requests on disconnect', () => {
    const panel = createAcpPanelState();
    applyAcpEvent(panel, {
      type: 'permissionRequested',
      requestId: 'perm-1',
      title: 'Write schema.dbml',
      options: [{ optionId: 'allow', name: 'Allow once', kind: 'allow_once' }],
    });
    expect(panel.pendingPermissions).toHaveLength(1);

    applyAcpEvent(panel, { type: 'stateChanged', state: 'disconnected' });
    expect(panel.pendingPermissions).toHaveLength(0);
  });

  it('a new connection drops the permissions, modes and options of the previous agent', () => {
    const panel = createAcpPanelState();
    applyAcpEvent(panel, { type: 'permissionRequested', requestId: 'perm-1', title: 'Write', options: [] });
    applyAcpEvent(panel, { type: 'modesUpdated', currentModeId: 'ask', modes: [{ id: 'ask', name: 'Ask' }] });
    applyAcpEvent(panel, { type: 'configOptionsUpdated', options: [{ id: 'model', name: 'Model', currentValue: 'a', choices: [] }] });

    applyAcpEvent(panel, { type: 'stateChanged', state: 'connecting', agentName: 'B' });

    expect(panel.pendingPermissions).toEqual([]);
    expect(panel.modes).toEqual([]);
    expect(panel.currentModeId).toBeUndefined();
    expect(panel.configOptions).toEqual([]);
    expect(panel.agentName).toBe('B');
  });

  it('adds a notice (not a saved message role) when the agent cannot restore the context', () => {
    const panel = createAcpPanelState();
    applyAcpEvent(panel, { type: 'contextNotRestored' });
    expect(panel.messages).toEqual([{ role: 'notice', text: ACP_TEXT.CONTEXT_NOT_RESTORED }]);
  });

  it('keeps the login methods until the session is ready or ends', () => {
    const panel = createAcpPanelState();
    const methods = [{ id: 'oauth', name: 'Log in with Google' }];
    applyAcpEvent(panel, { type: 'authRequired', methods });
    expect(panel.pendingAuth).toEqual(methods);

    applyAcpEvent(panel, { type: 'stateChanged', state: 'ready' });
    expect(panel.pendingAuth).toEqual([]);

    applyAcpEvent(panel, { type: 'authRequired', methods });
    applyAcpEvent(panel, { type: 'stateChanged', state: 'disconnected' });
    expect(panel.pendingAuth).toEqual([]);
  });

  it('replaces the plan on every update and a new connection drops it', () => {
    const panel = createAcpPanelState();
    applyAcpEvent(panel, {
      type: 'plan',
      entries: [
        { content: 'A', status: 'pending' },
        { content: 'B', status: 'pending' },
      ],
    });
    applyAcpEvent(panel, {
      type: 'plan',
      entries: [
        { content: 'A', status: 'completed' },
        { content: 'B', status: 'in_progress' },
        { content: 'C', status: 'pending' },
      ],
    });
    expect(panel.plan.map((e) => e.status)).toEqual(['completed', 'in_progress', 'pending']);

    applyAcpEvent(panel, { type: 'stateChanged', state: 'connecting' });
    expect(panel.plan).toEqual([]);
  });

  it('keeps the announced commands and drops them with the agent', () => {
    const panel = createAcpPanelState();
    applyAcpEvent(panel, { type: 'commands', list: [{ name: 'review', description: 'Revisa' }] });
    expect(panel.commands).toEqual([{ name: 'review', description: 'Revisa' }]);

    applyAcpEvent(panel, { type: 'stateChanged', state: 'disconnected' });
    expect(panel.commands).toEqual([]);
  });

  it('keeps the tool diff when a later update brings no content', () => {
    const panel = createAcpPanelState();
    const diffs = [{ path: '/w/a.dbml', oldText: 'a\nb', newText: 'a\nc\nd' }];
    applyAcpEvent(panel, { type: 'toolCallUpdated', toolCallId: 't1', title: 'Edit', status: 'in_progress', diffs });
    applyAcpEvent(panel, { type: 'toolCallUpdated', toolCallId: 't1', title: '', status: 'completed' });

    expect(panel.toolDiffs.t1).toEqual(diffs);
    expect(panel.messages[0].toolStatus).toBe('completed');
    expect(diffLineCounts(diffs[0])).toEqual({ added: 2, removed: 1 });
    expect(diffLineCounts({ path: 'n', newText: 'x\ny' })).toEqual({ added: 2, removed: 0 });
  });

  it('parses whitespace-separated arguments in agent profile', () => {
    const profile = parseAgentProfile(' gemini ', ' --experimental-acp   --verbose ', 'Gemini');
    expect(profile).toEqual({
      label: 'Gemini',
      command: 'gemini',
      args: ['--experimental-acp', '--verbose'],
    });
  });
});
