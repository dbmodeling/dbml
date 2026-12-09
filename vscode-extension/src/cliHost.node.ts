import type { CliHost } from './cliHost.js';
import { launchLocalRelay } from './collab/localRelay.node.js';
import { launchRtcEdge } from './collab/rtcEdge.node.js';
import { readGitHead } from './gitHead.js';
import { checkCli, runIntrospect, runTestConnection } from './introspect.js';

/** Host Node: executa a CLI instalada na máquina. */
export const nodeCliHost: CliHost = {
  checkCli,
  testConnection: runTestConnection,
  introspect: runIntrospect,
  readGitHead: (fsPath) => readGitHead(fsPath),
  launchLocalRelay,
  launchRtcEdge,
};
