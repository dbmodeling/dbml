/**
 * Valores compartilhados entre o host da extensão (`src/`) e o webview (`webview/`).
 * Não importa nada: roda tanto no Node quanto no navegador.
 */

/** Id do elemento raiz do app dentro do HTML do webview. */
export const DIAGRAM_ROOT_ID = 'app';

/** Classe do placeholder de carregamento (estilizada pelo HTML do host). */
export const DIAGRAM_PLACEHOLDER_CLASS = 'diagram-placeholder';

/** Comandos enviados pelo webview ao host (campo `command`). */
export const DIAGRAM_COMMAND = {
  READY: 'ready',
} as const;

/** Eventos enviados pelo host ao webview (campo `type`). */
export const DIAGRAM_EVENT = {
  INIT: 'init',
} as const;
