/**
 * Fila serializada de edições remotas (CRDT) sobre o `TextDocument` do VS Code.
 *
 * Evita laços de eco e teclas locais perdidas quando atualizações remotas do `Y.Text` chegam
 * enquanto o usuário digita no VS Code.
 */

export interface TextReplaceRange {
  startOffset: number;
  endOffset: number;
  insertText: string;
}

/**
 * Menor substituição de um único trecho que transforma `current` em `next`,
 * ou `null` quando os textos já são idênticos.
 */
export function computeMinimalEdit(current: string, next: string): TextReplaceRange | null {
  if (current === next) return null;

  let start = 0;
  const minLen = Math.min(current.length, next.length);
  while (start < minLen && current.charCodeAt(start) === next.charCodeAt(start)) {
    start += 1;
  }

  let endCurrent = current.length;
  let endNext = next.length;
  while (
    endCurrent > start &&
    endNext > start &&
    current.charCodeAt(endCurrent - 1) === next.charCodeAt(endNext - 1)
  ) {
    endCurrent -= 1;
    endNext -= 1;
  }

  return {
    startOffset: start,
    endOffset: endCurrent,
    insertText: next.slice(start, endNext),
  };
}

/**
 * Serializa as aplicações assíncronas de `WorkspaceEdit` remotos e expõe `isApplying`, para o
 * `onDidChangeTextDocument` ignorar as edições que a própria fila causou (sem ecoá-las de volta).
 */
export class RemoteEditQueue {
  private chain: Promise<void> = Promise.resolve();
  private applyingCount = 0;

  /** `true` enquanto uma edição remota da fila está sendo aplicada ao documento. */
  get isApplying(): boolean {
    return this.applyingCount > 0;
  }

  /**
   * Enfileira `applyFn` para rodar só depois de todas as edições remotas já enfileiradas terminarem.
   */
  enqueue(applyFn: () => Promise<void>): Promise<void> {
    const task = this.chain.then(async () => {
      this.applyingCount += 1;
      try {
        await applyFn();
      } finally {
        this.applyingCount -= 1;
      }
    });
    this.chain = task.catch(() => undefined);
    return task;
  }
}
