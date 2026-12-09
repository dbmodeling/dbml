import * as vscode from 'vscode';

/** Serializa o sidecar com chaves ordenadas em todos os níveis (diff estável, igual ao `BTreeMap` do Rust). */
export function serializeSidecar(layout: unknown): string {
  return JSON.stringify(
    layout,
    (_key, value) =>
      value && typeof value === 'object' && !Array.isArray(value)
        ? Object.fromEntries(Object.keys(value).sort().map((key) => [key, value[key]]))
        : value,
    2
  );
}

/** Grava o sidecar `<schema>.dbml.layout.json` de forma atômica (arquivo temporário + rename). */
export async function writeSidecarAtomic(sidecarUri: vscode.Uri, layout: unknown): Promise<void> {
  const temp = sidecarUri.with({ path: `${sidecarUri.path}.tmp-${Date.now()}-${Math.random().toString(36).slice(2)}` });
  try {
    await vscode.workspace.fs.writeFile(temp, new TextEncoder().encode(serializeSidecar(layout)));
    await vscode.workspace.fs.rename(temp, sidecarUri, { overwrite: true });
  } catch (err) {
    try {
      await vscode.workspace.fs.delete(temp);
    } catch {
      // o temporário pode nem existir
    }
    throw err;
  }
}
