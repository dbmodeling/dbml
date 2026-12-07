/**
 * Barrel do workbench: a implementação vive em `./workbench/` (fachada + controllers/views).
 * Mantém os imports existentes (`src/index.ts`, `canvas.ts`, testes, CLI e VS Code).
 */
export { Dirty, Workbench, diagnosticLabels, isFatalWasmError, mountWorkbench } from './workbench/index';
