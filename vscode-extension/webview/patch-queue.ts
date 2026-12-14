import { DIAGRAM_COMMAND, type DiagramToHost } from '../shared/protocol.js';
import type { EditCommand } from './commands.js';
import type { TextPatch } from './scene-types.js';

/** Texto e versão do documento que o webview acredita estar no host. */
export interface DocumentState {
  source: string;
  version: number;
}

export interface PatchRequest {
  command: EditCommand;
  /** Roda depois que o host confirmou e o estado local já reflete o patch (ex.: selecionar a tabela criada). */
  after?: (patch: TextPatch) => void;
  /** Falha do núcleo (comando recusado) ou do host; sem isto vale `deps.onError`. */
  onError?: (message: string) => void;
}

export interface PatchQueueDeps {
  /** `apply_command` do núcleo Wasm. */
  apply: (source: string, command: EditCommand) => TextPatch;
  state: { read(): DocumentState | undefined; write(next: DocumentState): void };
  post: (message: DiagramToHost) => void;
  /** Estado local mudou (redesenhar). */
  onApplied: () => void;
  onError: (message: string) => void;
}

interface InFlight {
  id: number;
  patch: TextPatch;
  after?: (patch: TextPatch) => void;
  onError?: (message: string) => void;
}

/**
 * Fila de edições do diagrama. Cada comando vira patch textual mínimo no `dbml-wasm` e segue ao host
 * (`apply_patch`, que aplica um `WorkspaceEdit` e portanto entra no undo nativo). Só um patch voa por
 * vez: o seguinte é calculado sobre o texto já confirmado, então `base_version` e `expected_source`
 * nunca saem velhos.
 */
export class PatchQueue {
  private nextId = 1;
  private inflight: InFlight | undefined;
  private readonly waiting: PatchRequest[] = [];

  constructor(private readonly deps: PatchQueueDeps) {}

  submit(request: PatchRequest): void {
    this.waiting.push(request);
    this.pump();
  }

  /** Confirmação do host (`result`). Devolve `false` se o id não é do patch em voo. */
  handleResult(result: { id: number; version?: number; error?: string }): boolean {
    const current = this.inflight;
    if (!current || current.id !== result.id) return false;
    this.inflight = undefined;
    if (result.error !== undefined) {
      (current.onError ?? this.deps.onError)(result.error);
    } else {
      const state = this.deps.state.read();
      const updated = current.patch.updated_source;
      if (state && updated !== undefined) {
        this.deps.state.write({ source: updated, version: result.version ?? state.version });
        current.after?.(current.patch);
        this.deps.onApplied();
      }
    }
    this.pump();
    return true;
  }

  private pump(): void {
    while (!this.inflight) {
      const request = this.waiting.shift();
      const state = this.deps.state.read();
      if (!request || !state) return;
      let patch: TextPatch;
      try {
        patch = this.deps.apply(state.source, request.command);
      } catch (err) {
        (request.onError ?? this.deps.onError)(err instanceof Error ? err.message : String(err));
        continue;
      }
      if (patch.updated_source === undefined || patch.updated_source === state.source) continue;
      const id = this.nextId++;
      this.inflight = { id, patch, after: request.after, onError: request.onError };
      this.deps.post({
        command: DIAGRAM_COMMAND.APPLY_PATCH,
        id,
        base_version: state.version,
        patch: { range: patch.range, new_text: patch.new_text, expected_source: state.source },
      });
    }
  }
}
