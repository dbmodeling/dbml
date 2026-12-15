/**
 * Base comum dos transportes do Canvas (VS Code e WebSocket): versão do documento, registro de
 * callbacks e correlação de pedidos pendentes por `id`.
 */

import type { AgentCommand, AgentEvent } from '../acp-protocol';
import { GIT_BASE_ERROR, TRANSPORT_ERROR } from '../constants';
import type {
  DocumentMetadata,
  GitBaseErrorCode,
  GitBaseResult,
  HostTransport,
  SidecarLayout,
  TextPatch,
} from '../types';

/**
 * Última versão do documento conhecida pelo transporte (#51). Patches e salvamentos a citam como
 * `base_version`; o host recusa o que foi calculado sobre outra versão. Só avança (mensagens fora de
 * ordem não a fazem recuar); `reset` vale para a primeira mensagem de uma conexão nova.
 */
export class DocumentVersion {
  private value: number | null = null;

  public adopt(version: unknown, reset = false): void {
    if (typeof version !== 'number' || !Number.isFinite(version)) return;
    if (reset || this.value === null || version > this.value) this.value = version;
  }

  /** Versão a enviar como `base_version`; falha se ainda nenhum documento chegou do host. */
  public base(): number {
    if (this.value === null) throw new Error(TRANSPORT_ERROR.NOT_SYNCED);
    return this.value;
  }
}

const GIT_BASE_CODES: readonly string[] = Object.values(GIT_BASE_ERROR);

/**
 * Converte a resposta `git_base_result` (CLI ou VS Code) em `GitBaseResult`. `source` presente é
 * sucesso; senão vale `error_code` (desconhecido vira `other`) com a mensagem do host.
 */
export function parseGitBaseResult(msg: { source?: unknown; error?: unknown; error_code?: unknown }): GitBaseResult {
  if (typeof msg.source === 'string') return { ok: true, source: msg.source };
  const code = typeof msg.error_code === 'string' && GIT_BASE_CODES.includes(msg.error_code)
    ? (msg.error_code as GitBaseErrorCode)
    : GIT_BASE_ERROR.OTHER;
  return { ok: false, code, message: typeof msg.error === 'string' ? msg.error : '' };
}

/** Par `resolve`/`reject` de uma promessa aguardando a resposta do host. */
export type Waiter<T> = { resolve: (r: T) => void; reject: (e: Error) => void };

export type DocumentUpdateCallback = (source: string, layout?: SidecarLayout, meta?: DocumentMetadata) => void;
export type ExternalChangeCallback = (newSource: string, documentId?: string) => void;

/** Rejeita todos os pedidos de `map` com o erro de `makeError` (chamado por pedido) e o esvazia. */
export function rejectAll<T>(map: Map<number, Waiter<T>>, makeError: () => Error): void {
  for (const p of map.values()) p.reject(makeError());
  map.clear();
}

/** Resposta `result` (genérica) de um pedido: adota a versão e resolve/rejeita o `id`. */
export interface ResultMessage {
  id: number;
  version?: unknown;
  error?: string;
}

/**
 * Estado e plumbing compartilhados. Subclasses implementam o canal (postMessage ou socket) e as
 * operações que dependem dele.
 */
export abstract class BaseHostTransport implements HostTransport {
  protected readonly version = new DocumentVersion();
  protected readonly abort = new AbortController();
  protected requestSeq = 0;
  protected readonly pending = new Map<number, Waiter<void>>();
  protected readonly pendingGitBase = new Map<number, Waiter<GitBaseResult>>();
  protected updateCallback?: DocumentUpdateCallback;
  protected externalChangeCallback?: ExternalChangeCallback;
  protected acpEventCallback?: (event: AgentEvent) => void;
  protected connectionsChangedCallback?: () => void;

  public abstract sendPatch(patch: TextPatch): Promise<void>;
  public abstract saveLayout(layout: SidecarLayout, documentId?: string): Promise<void>;
  public abstract sendAcpCommand(command: AgentCommand): void;
  public abstract close(): void;

  public onDocumentUpdated(callback: DocumentUpdateCallback): void {
    this.updateCallback = callback;
  }

  public onFileChangedExternally(callback: ExternalChangeCallback): void {
    this.externalChangeCallback = callback;
  }

  public onAcpEvent(callback: (event: AgentEvent) => void): void {
    this.acpEventCallback = callback;
  }

  public onConnectionsChanged(callback: () => void): void {
    this.connectionsChangedCallback = callback;
  }

  /** Repassa um evento ACP recebido do host, se houver payload e alguém escutando. */
  protected emitAcpEvent(payload: unknown): void {
    if (this.acpEventCallback && payload) this.acpEventCallback(payload as AgentEvent);
  }

  /** Trata a resposta `result` de um pedido genérico. */
  protected settleResult(msg: ResultMessage): void {
    this.version.adopt(msg.version);
    const p = this.pending.get(msg.id);
    this.pending.delete(msg.id);
    if (msg.error) p?.reject(new Error(msg.error)); else p?.resolve();
  }

  /** Trata `git_base_result`: sempre resolve (erros de git viram `{ ok: false }`). */
  protected settleGitBase(msg: { id: number; source?: unknown; error?: unknown; error_code?: unknown }): void {
    const p = this.pendingGitBase.get(msg.id);
    this.pendingGitBase.delete(msg.id);
    p?.resolve(parseGitBaseResult(msg));
  }
}
