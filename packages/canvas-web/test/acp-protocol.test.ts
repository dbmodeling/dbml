import { describe, expect, it } from 'vitest';
import { applyAcpEvent, createAcpPanelState, parseAgentProfile } from '../src/acp-protocol';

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

  it('parses whitespace-separated arguments in agent profile', () => {
    const profile = parseAgentProfile(' gemini ', ' --experimental-acp   --verbose ', 'Gemini');
    expect(profile).toEqual({
      label: 'Gemini',
      command: 'gemini',
      args: ['--experimental-acp', '--verbose'],
    });
  });
});
