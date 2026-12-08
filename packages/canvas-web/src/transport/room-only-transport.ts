/**
 * Transporte do modo "só sala": o shell servido pelo `dbml relay` (ou aberto por um link de convite)
 * não tem sessão de documento, então não há `/ws` clássico. O texto e o layout vêm só da sala ao vivo
 * (`CollabController`); gravar no host é um no-op silencioso (a sala é a fonte da verdade).
 */

import type { AgentCommand } from '../acp-protocol';
import { COLLAB_SHELL_MODE } from '../constants';
import type { HostTransport, SidecarLayout, TextPatch } from '../types';
import { BaseHostTransport } from './base-transport';
import { WebSocketTransport } from './websocket-transport';

export class RoomOnlyTransport extends BaseHostTransport {
  public sendPatch(_patch: TextPatch): Promise<void> {
    return Promise.resolve();
  }

  public saveLayout(_layout: SidecarLayout, _documentId?: string): Promise<void> {
    return Promise.resolve();
  }

  public sendAcpCommand(_command: AgentCommand): void {
    // Sem sessão de documento no host: nada a enviar.
  }

  public close(): void {
    this.abort.abort();
  }
}

/**
 * `true` quando o shell não deve abrir o `/ws` clássico: o servidor sinalizou o modo relay
 * (`<meta name="dbml-mode" content="relay">`, opcional) ou a página foi aberta por um link de convite
 * (`#room=`), caso em que quem entra edita só a sala, nunca o arquivo do Host.
 */
export function isRoomOnlyShell(
  doc: Pick<Document, 'querySelector'> = document,
  loc: Pick<Location, 'hash'> = window.location,
): boolean {
  const meta = doc.querySelector<HTMLMetaElement>(`meta[name="${COLLAB_SHELL_MODE.META_NAME}"]`);
  if (meta?.content === COLLAB_SHELL_MODE.META_RELAY) return true;
  return loc.hash.includes(COLLAB_SHELL_MODE.ROOM_HASH_MARKER);
}

/** Transporte do shell: só sala quando não há sessão de documento; senão o `/ws` clássico. */
export function createShellTransport(): HostTransport {
  return isRoomOnlyShell() ? new RoomOnlyTransport() : new WebSocketTransport();
}
