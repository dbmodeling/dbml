import type * as vscode from 'vscode';
import { CONNECTION_SECRET_KEY_PREFIX, SAVEABLE_DIALECTS } from './constants.js';
import type { SavedConnection } from './treeModel.js';

/** Chave do `SecretStorage` da conexão guardada de um banco (a mesma que o fluxo "Conectar ao banco" grava). */
export const connectionSecretKey = (dialect: SavedConnection['dialect']): string => CONNECTION_SECRET_KEY_PREFIX + dialect;

/**
 * Conexões que o fluxo "Conectar ao banco" guardou, uma por banco. O `SecretStorage` não lista
 * chaves, então consulta cada banco guardável.
 */
export async function listSavedConnections(secrets: Pick<vscode.SecretStorage, 'get'>): Promise<SavedConnection[]> {
  const found: SavedConnection[] = [];
  for (const dialect of SAVEABLE_DIALECTS) {
    const connectionString = await secrets.get(connectionSecretKey(dialect));
    if (connectionString) found.push({ dialect, connectionString });
  }
  return found;
}
