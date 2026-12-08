/**
 * Browser / web VS Code extension host stub for ACP (process spawning is unavailable).
 */

import { ACP_WEB_UNAVAILABLE_REASON } from './constants.js';
import type { AcpHost } from './acpHost.js';

export const webAcpHost: AcpHost = {
  createSession(_workspaceRoot, callbacks) {
    return {
      async handleCommand() {
        callbacks.emitEvent({ type: 'error', message: ACP_WEB_UNAVAILABLE_REASON });
      },
      dispose() {},
    };
  },
};
