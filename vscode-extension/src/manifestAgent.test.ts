import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { AGENT_COMMAND_ID, AGENT_CONTEXT_KEY, AGENT_VIEW_ID } from './constants.js';

const read = (relative: string) => readFileSync(fileURLToPath(new URL(relative, import.meta.url)), 'utf-8');
const manifest = JSON.parse(read('../package.json'));

describe('manifesto: agente ACP (ADR 0015)', () => {
  it('a view do agente só aparece quando o host Node registra o agente', () => {
    const views: Array<{ id: string; type: string; when?: string }> = Object.values(manifest.contributes.views).flat() as never;
    const view = views.find((v) => v.id === AGENT_VIEW_ID);
    expect(view?.type).toBe('webview');
    expect(view?.when).toBe(AGENT_CONTEXT_KEY);
  });

  it('os comandos do agente existem e ficam fora da paleta sem agente', () => {
    const declared = new Set<string>(manifest.contributes.commands.map((c: { command: string }) => c.command));
    const palette: Array<{ command: string; when?: string }> = manifest.contributes.menus.commandPalette;
    for (const id of Object.values(AGENT_COMMAND_ID)) {
      expect(declared.has(id)).toBe(true);
      expect(palette.find((p) => p.command === id)?.when).toBe(AGENT_CONTEXT_KEY);
    }
  });

  it('não há mais configuração do comando do agente nem o SDK TypeScript', () => {
    const props = Object.keys(manifest.contributes.configuration.properties);
    expect(props.some((p) => /acp/i.test(p))).toBe(false);
    expect(manifest.capabilities.untrustedWorkspaces.restrictedConfigurations).toEqual(['dbmodeling.cliPath']);
    expect(JSON.stringify(manifest)).not.toContain('@agentclientprotocol');
    expect(read('../package-lock.json')).not.toContain('@agentclientprotocol');
  });

  it('workspace não confiável e virtual: o manifesto avisa que o agente fica desativado', () => {
    expect(manifest.capabilities.untrustedWorkspaces.supported).toBe('limited');
    expect(manifest.capabilities.untrustedWorkspaces.description).toMatch(/agentes ACP/);
    expect(manifest.capabilities.virtualWorkspaces.description).toMatch(/agentes ACP/);
  });

  it('o bundle web não registra o agente (sem processo no navegador)', () => {
    const web = read('./extension.web.ts');
    expect(web).not.toMatch(/agentLauncher|acpBridge\.node|nodeAgentLauncher/);
    const node = read('./extension.ts');
    expect(node).toMatch(/nodeAgentLauncher/);
  });

  it('o esbuild gera o bundle da view do agente', () => {
    expect(read('../esbuild.js')).toContain('dist/agent.js');
  });
});
