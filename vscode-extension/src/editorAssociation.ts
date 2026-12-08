import * as vscode from 'vscode';
import { DEFAULT_EDITOR_CONFIG, DEFAULT_EDITOR_MODE, DIAGRAM_EDITOR_VIEW_TYPE, type DefaultEditorMode } from './constants.js';

const PATTERN = '*.dbml';

export type DefaultEditor = DefaultEditorMode;

/**
 * Nova `workbench.editorAssociations` para o modo escolhido, ou `undefined` se nada precisa mudar.
 * Só toca na associação `*.dbml` do próprio DB Modeling; o resto das associações do usuário é preservado.
 * Os modos "text" e "both" abrem o texto primeiro (no "both" o diagrama vem de `openTextAndDiagram.ts`),
 * então nenhum dos dois mantém a associação do canvas.
 */
export function associationsFor(current: unknown, mode: DefaultEditor): Record<string, string> | undefined {
  if (current !== undefined && current !== null && (typeof current !== 'object' || Array.isArray(current))) return undefined;
  const map = { ...((current as Record<string, string> | undefined) ?? {}) };
  if (mode === DEFAULT_EDITOR_MODE.CANVAS) {
    if (map[PATTERN] === DIAGRAM_EDITOR_VIEW_TYPE) return undefined;
    map[PATTERN] = DIAGRAM_EDITOR_VIEW_TYPE;
    return map;
  }
  if (map[PATTERN] !== DIAGRAM_EDITOR_VIEW_TYPE) return undefined;
  delete map[PATTERN];
  return map;
}

/**
 * Modo escolhido pelo usuário (nível do usuário, senão o padrão do manifesto; valor desconhecido cai em "text").
 *
 * Não lê `workspaceValue` de propósito: a configuração é `scope: application` (ver `package.json`, guardado
 * em `manifest.test.ts`), então o VS Code nem aceita o valor de workspace. Trocar para `window` faria um
 * workspace em "canvas" vazar para o `workbench.editorAssociations` do usuário, que o `syncDefaultEditor`
 * grava no escopo global.
 */
export function readDefaultEditor(): DefaultEditor {
  const info = vscode.workspace.getConfiguration(DEFAULT_EDITOR_CONFIG.SECTION).inspect<string>(DEFAULT_EDITOR_CONFIG.KEY);
  const value = info?.globalValue ?? info?.defaultValue;
  return value === DEFAULT_EDITOR_MODE.CANVAS || value === DEFAULT_EDITOR_MODE.BOTH ? value : DEFAULT_EDITOR_MODE.TEXT;
}

/** Reflete `dbmodeling.defaultEditor` em `workbench.editorAssociations` (usuário). */
export async function syncDefaultEditor(): Promise<void> {
  const workbench = vscode.workspace.getConfiguration('workbench');
  const current = workbench.inspect<unknown>('editorAssociations')?.globalValue;
  const next = associationsFor(current, readDefaultEditor());
  if (next) await workbench.update('editorAssociations', next, vscode.ConfigurationTarget.Global);
}
