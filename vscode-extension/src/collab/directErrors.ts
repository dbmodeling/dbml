/** Traduz os erros da sala direta (código estável + mensagem do `rtc-edge`) para o texto da UI. */
import { COLLAB_RTC_EDGE, COLLAB_TEXT } from '../constants.js';
import { RtcEdgeError } from './rtcEdge.js';

export function directErrorText(err: unknown): string {
  const message = err instanceof Error ? err.message : String(err);
  const code = err instanceof RtcEdgeError ? err.code : undefined;
  const lower = message.toLowerCase();
  if (code === COLLAB_RTC_EDGE.ERROR_INVITE_EXPIRED || lower.includes(COLLAB_RTC_EDGE.MESSAGE_INVITE_EXPIRED)) return COLLAB_TEXT.INVITE_EXPIRED;
  if (lower.includes(COLLAB_RTC_EDGE.MESSAGE_INVITE_USED)) return COLLAB_TEXT.INVITE_USED;
  if (code === COLLAB_RTC_EDGE.ERROR_INVALID_INVITE) return COLLAB_TEXT.INVITE_INVALID;
  return COLLAB_TEXT.directFailed(message);
}
