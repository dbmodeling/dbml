/**
 * Cliente do processo `dbml acp-bridge` (ADR 0015): JSON de uma linha no stdio. Não importa `vscode`
 * nem `child_process`: o processo vem por [`BridgeSpawner`], então os testes usam um processo falso.
 *
 * - stdout: `AgentEvent`s (repassados a `onEvent`) e pedidos de arquivo do agente (`fsRead`/`fsWrite`),
 *   que a extensão atende pelo buffer aberto (`BridgeFiles`) e responde pelo stdin.
 * - stderr: vai para o log, nunca fica sem leitura (um pipe cheio travaria o agente).
 * - fim do processo sem `dispose`: `stateChanged` Disconnected + `error` (a view mostra "Tentar de novo").
 */
import { AGENT_BRIDGE, AGENT_TEXT } from './constants.js';
import {
  AGENT_COMMAND,
  AGENT_EVENT,
  BRIDGE_FS,
  CONNECTION_STATE,
  type AgentCommand,
  type AgentEvent,
  type BridgeFsReply,
  type BridgeFsRequest,
} from '../shared/agent.js';

/** O que o bridge precisa de um processo filho. */
export interface BridgeProcess {
  write(text: string): void;
  endInput(): void;
  kill(): void;
  onStdout(listener: (chunk: string) => void): void;
  onStderr(listener: (chunk: string) => void): void;
  onExit(listener: (code: number | null) => void): void;
  /** Falha ao iniciar (ex.: ENOENT) ou erro do processo; o `exit` pode não vir. */
  onError(listener: (error: Error) => void): void;
}

/** Inicia o processo sem shell: `command` é o executável e `args` vão como estão. */
export type BridgeSpawner = (command: string, args: readonly string[]) => BridgeProcess;

/** Arquivos que o agente lê e grava, pelos buffers abertos do VS Code. */
export interface BridgeFiles {
  /** Conteúdo do buffer aberto, ou `null` quando o arquivo não está aberto (o bridge lê do disco). */
  read(path: string): Promise<string | null>;
  /** `true` quando a gravação foi aplicada no buffer; `false` manda o bridge gravar no disco. */
  write(path: string, content: string): Promise<boolean>;
}

export interface BridgeLog {
  appendLine(line: string): void;
}

export interface AcpBridgeOptions {
  spawn: BridgeSpawner;
  /** Executável do `dbml`. */
  command: string;
  /** Raiz do workspace que o agente pode acessar. */
  root: string;
  files: BridgeFiles;
  log: BridgeLog;
  onEvent(event: AgentEvent): void;
}

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null;

export class AcpBridge {
  private readonly process: BridgeProcess;
  private buffer = '';
  private stderrTail = '';
  private ended = false;
  private disposed = false;
  private killTimer: ReturnType<typeof setTimeout> | undefined;
  /** Raiz com que o processo foi iniciado (muda de workspace = novo processo). */
  readonly root: string;

  constructor(private readonly options: AcpBridgeOptions) {
    this.root = options.root;
    this.process = options.spawn(options.command, [AGENT_BRIDGE.SUBCOMMAND, AGENT_BRIDGE.ROOT_FLAG, options.root]);
    this.process.onStdout((chunk) => this.onStdout(chunk));
    this.process.onStderr((chunk) => this.onStderr(chunk));
    this.process.onError((error) => this.finish(error.message));
    this.process.onExit((code) => this.finish(AGENT_TEXT.EXITED(code, this.stderrTail.trim())));
  }

  /** `true` enquanto o processo aceita comandos. */
  get running(): boolean {
    return !this.ended && !this.disposed;
  }

  send(command: AgentCommand): boolean {
    if (!this.running) return false;
    this.process.write(JSON.stringify(command) + AGENT_BRIDGE.NEWLINE);
    return true;
  }

  /** Fecha o stdin (o bridge encerra o agente e sai); depois de `KILL_GRACE_MS` o processo é morto. */
  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    if (this.ended) return;
    this.process.write(JSON.stringify({ type: AGENT_COMMAND.DISCONNECT }) + AGENT_BRIDGE.NEWLINE);
    this.process.endInput();
    this.killTimer = setTimeout(() => this.process.kill(), AGENT_BRIDGE.KILL_GRACE_MS);
    this.killTimer.unref?.();
  }

  private finish(message: string): void {
    if (this.ended) return;
    this.ended = true;
    clearTimeout(this.killTimer);
    if (this.disposed) return;
    this.options.onEvent({ type: AGENT_EVENT.STATE_CHANGED, state: CONNECTION_STATE.DISCONNECTED });
    this.options.onEvent({ type: AGENT_EVENT.ERROR, message });
  }

  private onStderr(chunk: string): void {
    this.stderrTail = (this.stderrTail + chunk).slice(-AGENT_BRIDGE.STDERR_TAIL_CHARS);
    for (const line of chunk.split(/\r?\n/)) if (line) this.options.log.appendLine(line);
  }

  private onStdout(chunk: string): void {
    this.buffer += chunk;
    let newline = this.buffer.indexOf(AGENT_BRIDGE.NEWLINE);
    while (newline >= 0) {
      const line = this.buffer.slice(0, newline).trim();
      this.buffer = this.buffer.slice(newline + 1);
      if (line) this.onLine(line);
      newline = this.buffer.indexOf(AGENT_BRIDGE.NEWLINE);
    }
    // Linha sem fim acima do teto: lixo (o stdout só carrega JSON); descarta.
    if (this.buffer.length > AGENT_BRIDGE.MAX_LINE_CHARS) this.buffer = '';
  }

  private onLine(line: string): void {
    let message: unknown;
    try {
      message = JSON.parse(line);
    } catch {
      this.options.log.appendLine(line);
      return;
    }
    if (!isRecord(message) || typeof message.type !== 'string') return;
    if (message.type === BRIDGE_FS.READ || message.type === BRIDGE_FS.WRITE) {
      void this.serveFile(message as unknown as BridgeFsRequest);
      return;
    }
    this.options.onEvent(message as unknown as AgentEvent);
  }

  private async serveFile(request: BridgeFsRequest): Promise<void> {
    const reply = await this.answer(request);
    // Depois do `dispose` o stdin já fechou: a resposta não tem para onde ir.
    if (this.running) this.process.write(JSON.stringify(reply) + AGENT_BRIDGE.NEWLINE);
  }

  private async answer(request: BridgeFsRequest): Promise<BridgeFsReply> {
    try {
      if (request.type === BRIDGE_FS.READ) {
        return { type: BRIDGE_FS.READ_RESULT, id: request.id, content: await this.options.files.read(request.path) };
      }
      return { type: BRIDGE_FS.WRITE_RESULT, id: request.id, handled: await this.options.files.write(request.path, request.content) };
    } catch (err) {
      const error = err instanceof Error ? err.message : String(err);
      return request.type === BRIDGE_FS.READ
        ? { type: BRIDGE_FS.READ_RESULT, id: request.id, content: null, error }
        : { type: BRIDGE_FS.WRITE_RESULT, id: request.id, handled: false, error };
    }
  }
}
