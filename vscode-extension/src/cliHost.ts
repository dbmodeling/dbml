import type { LocalRelay } from './collab/manager.js';
import type { RtcEdge, RtcEdgeConfig } from './collab/rtcEdge.js';
import type { GitHeadResult } from './gitBase.js';
import type { IntrospectRequest, IntrospectResult, TestConnectionResult } from './introspect.js';

/**
 * Fronteira com a execução da CLI `dbml`. A implementação Node usa `child_process`
 * (`cliHost.node.ts`); o build web não pode importá-lo, então recebe uma versão que só recusa.
 */
export interface CliHost {
  /** Preenchido quando a CLI não pode rodar neste host (ex.: extension host web). */
  readonly unavailableReason?: string;
  /** Confere presença e versão; devolve a versão encontrada. */
  checkCli(cliPath: string): Promise<string>;
  testConnection(cliPath: string, req: IntrospectRequest): Promise<TestConnectionResult>;
  introspect(cliPath: string, req: IntrospectRequest): Promise<IntrospectResult>;
  /** Modo Comparar: conteúdo do arquivo local no `HEAD` do git (somente leitura). */
  readGitHead(fsPath: string): Promise<GitHeadResult>;
  /** Sala ao vivo na rede local: sobe `dbml relay` (ausente no host web). */
  launchLocalRelay?(cliPath: string): Promise<LocalRelay>;
  /** Sala ao vivo P2P: sobe `dbml rtc-edge` (segredos só no stdin); ausente no host web, que fica no WS. */
  launchRtcEdge?(cliPath: string, config: RtcEdgeConfig): Promise<RtcEdge>;
}
