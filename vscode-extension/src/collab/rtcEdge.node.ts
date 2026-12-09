/**
 * Sobe `dbml rtc-edge` pela CLI instalada (mesmo modelo do `localRelay.node.ts`). Só no extension
 * host Node: o web não tem processos e continua no WebSocket.
 *
 * - A configuração (com todos os segredos) vai numa linha JSON no **stdin**; nada por argv nem env.
 * - A porta chega no evento `listening` do **stdout** (um JSON por linha).
 * - `stop()` fecha o stdin: o edge encerra em até `RTC_SHUTDOWN_GRACE_MS`; se não sair, é morto.
 */
import { spawn } from 'node:child_process';
import { COLLAB_LIMITS } from '../../../packages/collab-protocol/src/index.js';
import { COLLAB_RTC_EDGE, COLLAB_TEXT } from '../constants.js';
import {
  edgeWsUrl,
  parseEdgeEvent,
  type EdgeTransportStatus,
  type RtcEdge,
  type RtcEdgeCommand,
  type RtcEdgeConfig,
  type RtcEdgeEvent,
} from './rtcEdge.js';

const NEWLINE = '\n';

export function launchRtcEdge(cliPath: string, config: RtcEdgeConfig): Promise<RtcEdge> {
  return new Promise((resolve, reject) => {
    // Segredos só pelo stdin: argv é só o subcomando e o ambiente é o herdado, sem acréscimos.
    const child = spawn(cliPath, [COLLAB_RTC_EDGE.SUBCOMMAND], { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
    let settled = false;
    let exited = false;
    let tail = '';
    let buffer = '';
    let status: EdgeTransportStatus = 'ws';
    const latest = new Map<string, RtcEdgeEvent>();
    const eventListeners = new Set<(event: RtcEdgeEvent) => void>();
    const exitListeners = new Set<() => void>();

    const remember = (chunk: Buffer): void => {
      tail = (tail + chunk.toString()).slice(-COLLAB_RTC_EDGE.MAX_OUTPUT_CHARS);
    };
    const kill = (): void => {
      if (child.exitCode === null && !exited) child.kill();
    };
    const fail = (err: Error): void => {
      if (settled) return;
      settled = true;
      clearTimeout(startTimer);
      kill();
      reject(err);
    };
    const startTimer = setTimeout(() => fail(new Error(COLLAB_TEXT.EDGE_START_TIMEOUT)), COLLAB_RTC_EDGE.START_TIMEOUT_MS);

    const handleEvent = (event: RtcEdgeEvent): void => {
      latest.set(event.event, event);
      if (event.event === COLLAB_RTC_EDGE.EVENT.TRANSPORT) status = event.via;
      if (event.event === COLLAB_RTC_EDGE.EVENT.LISTENING && !settled) {
        settled = true;
        clearTimeout(startTimer);
        const edge: RtcEdge = {
          port: event.port,
          mode: event.mode,
          hostKey: event.host_key,
          token: config.edge_token,
          get status() {
            return status;
          },
          wsUrl: (roomId) => edgeWsUrl(event.port, roomId, config.edge_token),
          send: (command: RtcEdgeCommand) => {
            if (!exited && child.stdin?.writable) child.stdin.write(JSON.stringify(command) + NEWLINE);
          },
          latest: <K extends RtcEdgeEvent['event']>(kind: K) => latest.get(kind) as Extract<RtcEdgeEvent, { event: K }> | undefined,
          onEvent: (listener) => {
            eventListeners.add(listener);
            return () => eventListeners.delete(listener);
          },
          onExit: (listener) => {
            if (exited) listener();
            else exitListeners.add(listener);
          },
          stop: () => {
            if (exited) return;
            child.stdin?.end();
            const killer = setTimeout(kill, COLLAB_LIMITS.RTC_SHUTDOWN_GRACE_MS + COLLAB_RTC_EDGE.KILL_SLACK_MS);
            killer.unref();
          },
        };
        resolve(edge);
        return;
      }
      for (const listener of [...eventListeners]) listener(event);
    };

    child.stdout?.on('data', (chunk: Buffer) => {
      buffer += chunk.toString();
      let newline = buffer.indexOf(NEWLINE);
      while (newline >= 0) {
        const event = parseEdgeEvent(buffer.slice(0, newline));
        buffer = buffer.slice(newline + 1);
        if (event) handleEvent(event);
        newline = buffer.indexOf(NEWLINE);
      }
      // Linha sem fim acima do teto: lixo (o stdout só carrega eventos); descarta.
      if (buffer.length > COLLAB_RTC_EDGE.MAX_LINE_CHARS) buffer = '';
    });
    child.stderr?.on('data', remember);
    child.on('error', (err) => fail(err));
    child.on('exit', () => {
      exited = true;
      if (!settled) {
        fail(new Error(`${COLLAB_TEXT.EDGE_START_EXITED} ${tail.trim()}`.trim()));
        return;
      }
      for (const listener of [...exitListeners]) listener();
    });
    // EPIPE no stdin (o filho morreu cedo) é tratado pelo evento `exit`.
    child.stdin?.on('error', () => undefined);
    child.stdin?.write(JSON.stringify(config) + NEWLINE);
  });
}
