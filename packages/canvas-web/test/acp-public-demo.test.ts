// @vitest-environment jsdom
/** `dbml run --public-demo`: o `index.html` traz `dbml-mode=demo` e o painel de agente some por inteiro. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { COLLAB_SHELL_MODE } from '../src/constants';
import { fakeTransport, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const AGENT_ACTIONS = ['ToggleAgentPanel', 'AuthenticateAcpAgent', 'StopAcpAgent'];

beforeEach(() => {
  installDomStubs();
  document.body.innerHTML = '';
  document.head.innerHTML = '';
  localStorage.clear();
});
afterEach(() => vi.unstubAllGlobals());

async function loaded(demo: boolean) {
  if (demo) {
    const meta = document.createElement('meta');
    meta.name = COLLAB_SHELL_MODE.META_NAME;
    meta.content = COLLAB_SHELL_MODE.META_DEMO;
    document.head.appendChild(meta);
  }
  const transport = fakeTransport();
  const mounted = mount(transport);
  transport.update('Table users { id int [pk] }', undefined, { saved: true });
  await frame();
  return mounted;
}

describe('painel de agente no modo de demonstração pública', () => {
  it('fora da demo o botão e as ações aparecem', async () => {
    const { workbench, root } = await loaded(false);
    expect(root.querySelector('[data-act="ToggleAgentPanel"]')).not.toBeNull();
    const ids = workbench.paletteItems().map((i) => i.id);
    for (const id of AGENT_ACTIONS) expect(ids).toContain(id);
  });

  it('na demo some o botão, a paleta e o menu, e a ação não abre o painel', async () => {
    const { workbench, root } = await loaded(true);
    expect(root.querySelector('[data-act="ToggleAgentPanel"]')).toBeNull();
    const ids = workbench.paletteItems().map((i) => i.id);
    for (const id of AGENT_ACTIONS) expect(ids).not.toContain(id);

    workbench.runAction('ToggleAgentPanel');
    await frame();
    expect(partsOf(workbench).state.acpPanel.open).toBe(false);
  });
});
