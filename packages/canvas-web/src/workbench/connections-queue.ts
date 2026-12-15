/**
 * Fila serial com contador de geração e supressão de eco por hash para o painel Conexões (ticket 20).
 */

import { CONNECTIONS_LIMITS } from '../constants';

export class SerialMutationQueue {
  private tail: Promise<void> = Promise.resolve();
  private generation = 0;
  private appliedGeneration = 0;

  get currentGeneration(): number {
    return this.generation;
  }

  get lastAppliedGeneration(): number {
    return this.appliedGeneration;
  }

  /**
   * Enfileira uma tarefa assíncrona para rodar estritamente após as anteriores.
   * Cada tarefa recebe sua geração monotônica e `isLatest()` para descartar resultados obsoletos.
   */
  enqueue<T>(work: (gen: number, isLatest: () => boolean) => Promise<T>): Promise<T> {
    const gen = ++this.generation;
    const isLatest = (): boolean => gen > this.appliedGeneration;
    const run = async (): Promise<T> => {
      const result = await work(gen, isLatest);
      if (gen > this.appliedGeneration) {
        this.appliedGeneration = gen;
      }
      return result;
    };
    const next = this.tail.then(run, run);
    this.tail = next.then(
      () => undefined,
      () => undefined
    );
    return next;
  }

  /** Aguarda todas as operações atualmente na fila terminarem. */
  flush(): Promise<void> {
    return this.tail;
  }
}

/**
 * Anel limitado de hashes das próprias gravações para ignorar ecos do watcher/WebSocket.
 */
export class OwnWriteHashTracker {
  private readonly hashes: string[] = [];

  record(hash: string): void {
    const existing = this.hashes.indexOf(hash);
    if (existing >= 0) this.hashes.splice(existing, 1);
    this.hashes.push(hash);
    if (this.hashes.length > CONNECTIONS_LIMITS.RECENT_HASHES_MAX) {
      this.hashes.shift();
    }
  }

  has(hash: string): boolean {
    return this.hashes.includes(hash);
  }

  clear(): void {
    this.hashes.length = 0;
  }
}
