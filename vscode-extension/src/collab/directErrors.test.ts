import { describe, expect, it } from 'vitest';
import { COLLAB_RTC_EDGE, COLLAB_TEXT } from '../constants.js';
import { directErrorText } from './directErrors.js';
import { RtcEdgeError } from './rtcEdge.js';

describe('directErrorText', () => {
  it('convite expirado (código estável ou mensagem do núcleo)', () => {
    expect(directErrorText(new RtcEdgeError('u1', COLLAB_RTC_EDGE.ERROR_INVITE_EXPIRED))).toBe(COLLAB_TEXT.INVITE_EXPIRED);
    expect(directErrorText(new RtcEdgeError('convite expirado; gere um convite novo', 'direct_failed'))).toBe(COLLAB_TEXT.INVITE_EXPIRED);
  });

  it('convite já usado', () => {
    expect(directErrorText(new RtcEdgeError('convite já usado', 'direct_failed'))).toBe(COLLAB_TEXT.INVITE_USED);
  });

  it('convite inválido ou adulterado', () => {
    expect(directErrorText(new RtcEdgeError('assinatura inválida', COLLAB_RTC_EDGE.ERROR_INVALID_INVITE))).toBe(COLLAB_TEXT.INVITE_INVALID);
  });

  it('outros erros viram a mensagem genérica com o detalhe', () => {
    expect(directErrorText(new RtcEdgeError('boom', 'direct_failed'))).toBe(COLLAB_TEXT.directFailed('boom'));
    expect(directErrorText(new Error('x'))).toBe(COLLAB_TEXT.directFailed('x'));
    expect(directErrorText('y')).toBe(COLLAB_TEXT.directFailed('y'));
  });
});
