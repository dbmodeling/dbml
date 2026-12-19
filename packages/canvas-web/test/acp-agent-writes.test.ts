// @vitest-environment jsdom
/** Escritas do agente na CLI Web: caminho absoluto no contexto do prompt e desfazer da escrita difundida. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AgentCommand } from '../src/acp-protocol';
import type { HostTransport } from '../src/types';
import { fakeTransport, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const ABSOLUTE_PATH = '/proj/db/schema.dbml';
const BEFORE = 'Table users {\n  id int [pk]\n}\n';
const AGENT_WRITE = `${BEFORE}Table orders {\n  id int [pk]\n}\n`;

/** Transporte da CLI: documento com caminho absoluto, comandos ACP e aviso de edição externa. */
function cliTransport() {
  const base = fakeTransport();
  const acpCommands: AgentCommand[] = [];
  let externalChange: ((src: string, documentId?: string) => void) | undefined;
  const transport: HostTransport & typeof base = Object.assign(base, {
    sendAcpCommand: (cmd: AgentCommand) => {
      acpCommands.push(cmd);
    },
    onFileChangedExternally: (cb: (src: string, documentId?: string) => void) => {
      externalChange = cb;
    },
  });
  return { transport, acpCommands, external: (src: string) => externalChange?.(src, ABSOLUTE_PATH) };
}

describe('escritas do agente na CLI Web', () => {
  beforeEach(() => {
    installDomStubs();
    vi.useRealTimers();
  });

  it('o contexto do prompt traz o caminho absoluto do arquivo ativo, não só o nome', async () => {
    const { transport, acpCommands } = cliTransport();
    const { workbench } = mount(transport);
    transport.update(BEFORE, undefined, { documentId: ABSOLUTE_PATH, title: 'schema.dbml', saved: true });
    await frame();

    partsOf(workbench).state.acpPanel.sendPrompt('adicione orders');

    expect(acpCommands.at(-1)).toMatchObject({
      type: 'sendPrompt',
      context: { dbmlPath: ABSOLUTE_PATH },
    });
  });

  it('desfazer volta o documento ao que era antes da escrita do agente', async () => {
    const { transport, external } = cliTransport();
    const { workbench } = mount(transport);
    transport.update(BEFORE, undefined, { documentId: ABSOLUTE_PATH, title: 'schema.dbml', saved: true });
    await frame();
    const parts = partsOf(workbench);

    external(AGENT_WRITE);
    expect(parts.state.source).toBe(AGENT_WRITE);

    parts.history.undo();
    expect(parts.state.source).toBe(BEFORE);
    // o servidor recebe o texto de volta como um patch comum
    await frame();
    expect(transport.patches.at(-1)?.updated_source).toBe(BEFORE);
  });
});
