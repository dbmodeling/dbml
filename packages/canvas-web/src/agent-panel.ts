/**
 * Barrel do painel ACP: a implementação vive em `./agent-panel/` (controller, store de sessões,
 * renderer de Markdown e view). Mantém a API exportada e os imports existentes (workbench, testes).
 */
export { AgentPanelController } from './agent-panel/index';
export type { AgentPanelHost, SavedWebSession } from './agent-panel/index';
