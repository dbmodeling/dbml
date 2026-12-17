/**
 * Modo demo pública (`dbml run --public-demo`): o servidor marca o `index.html` com
 * `<meta name="dbml-mode" content="demo">`. Na demo as edições são descartáveis; o cliente troca o aviso
 * de desconexão por um aviso neutro e guarda um rascunho local (`workbench/draft-controller.ts`).
 */

import { COLLAB_SHELL_MODE } from './constants';

export function isPublicDemo(doc: Pick<Document, 'querySelector'> | undefined = typeof document === 'undefined' ? undefined : document): boolean {
  if (!doc) return false;
  const meta = doc.querySelector<HTMLMetaElement>(`meta[name="${COLLAB_SHELL_MODE.META_NAME}"]`);
  return meta?.content === COLLAB_SHELL_MODE.META_DEMO;
}
