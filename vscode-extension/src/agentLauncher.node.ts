/** Lançador do agente no extension host Node: processo real e o `dbml` do pacote ou do PATH. */
import * as fs from 'node:fs';
import { resolveBridgeBinary } from './acpBinary.js';
import { spawnBridgeProcess } from './acpBridge.node.js';
import type { AgentLauncher } from './agentView.js';

export const nodeAgentLauncher: AgentLauncher = {
  spawn: spawnBridgeProcess,
  resolveBinary: (extensionPath) =>
    resolveBridgeBinary({
      extensionPath,
      platform: process.platform,
      arch: process.arch,
      pathEnv: process.env.PATH,
      exists: (file) => fs.existsSync(file),
    }),
};
