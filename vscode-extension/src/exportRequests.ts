import type { ExportDataBody, ExportImageFormat } from '../shared/protocol.js';
import { EXPORT_IMAGE_TIMEOUT_MS, NATIVE_FLOW_MESSAGE } from './constants.js';

/** Bytes ou texto prontos para gravar, devolvidos pelo diagrama. */
export type ExportDataReply = Extract<ExportDataBody, { data: string }>;

interface Pending {
  format: ExportImageFormat;
  resolve(reply: ExportDataReply): void;
  reject(error: Error): void;
  timer: ReturnType<typeof setTimeout>;
}

/**
 * Casa cada `export_request` enviado ao diagrama com o `export_data` que volta. Sem editor,
 * resposta com erro ou silêncio além do prazo, a promessa rejeita (o fluxo mostra a falha).
 */
export class ExportRequests {
  private readonly pending = new Map<number, Pending>();
  private sequence = 0;

  /** Registra um pedido e devolve o `id` que vai na mensagem e a promessa da resposta. */
  begin(format: ExportImageFormat, timeoutMs = EXPORT_IMAGE_TIMEOUT_MS): { id: number; reply: Promise<ExportDataReply> } {
    const id = ++this.sequence;
    const reply = new Promise<ExportDataReply>((resolve, reject) => {
      const timer = setTimeout(() => this.fail(id, new Error(NATIVE_FLOW_MESSAGE.EXPORT_TIMEOUT)), timeoutMs);
      this.pending.set(id, { format, resolve, reject, timer });
    });
    return { id, reply };
  }

  /** Aplica a resposta do diagrama; respostas sem pedido ou com outro formato são ignoradas. */
  settle(id: number, body: ExportDataBody): void {
    const entry = this.pending.get(id);
    if (!entry || entry.format !== body.format) return;
    this.pending.delete(id);
    clearTimeout(entry.timer);
    if (body.error !== undefined) entry.reject(new Error(body.error));
    else entry.resolve({ format: body.format, encoding: body.encoding, data: body.data });
  }

  /** Encerra o pedido com erro (editor fechado, mensagem não entregue, prazo). */
  fail(id: number, error: Error): void {
    const entry = this.pending.get(id);
    if (!entry) return;
    this.pending.delete(id);
    clearTimeout(entry.timer);
    entry.reject(error);
  }
}
