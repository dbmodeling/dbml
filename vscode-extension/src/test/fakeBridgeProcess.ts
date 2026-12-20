import type { BridgeProcess } from '../acpBridge.js';

/** Processo falso do `acp-bridge`: o teste escreve no "stdout" e lê o que a extensão mandou pelo "stdin". */
export class FakeBridgeProcess implements BridgeProcess {
  written: string[] = [];
  inputEnded = false;
  killed = false;
  command = '';
  args: readonly string[] = [];
  private out: Array<(chunk: string) => void> = [];
  private err: Array<(chunk: string) => void> = [];
  private exit: Array<(code: number | null) => void> = [];
  private fail: Array<(error: Error) => void> = [];
  write(text: string): void {
    this.written.push(text);
  }
  endInput(): void {
    this.inputEnded = true;
  }
  kill(): void {
    this.killed = true;
  }
  onStdout(l: (chunk: string) => void): void {
    this.out.push(l);
  }
  onStderr(l: (chunk: string) => void): void {
    this.err.push(l);
  }
  onExit(l: (code: number | null) => void): void {
    this.exit.push(l);
  }
  onError(l: (error: Error) => void): void {
    this.fail.push(l);
  }
  /** O bridge escreve uma linha JSON (evento do agente ou pedido de arquivo). */
  emit(message: unknown): void {
    this.out.forEach((l) => l(JSON.stringify(message) + '\n'));
  }
  stdout(text: string): void {
    this.out.forEach((l) => l(text));
  }
  stderr(text: string): void {
    this.err.forEach((l) => l(text));
  }
  end(code: number | null): void {
    this.exit.forEach((l) => l(code));
  }
  error(error: Error): void {
    this.fail.forEach((l) => l(error));
  }
  /** Comandos que a extensão escreveu no stdin, já em objeto. */
  get lines(): Array<Record<string, unknown>> {
    return this.written.map((w) => JSON.parse(w) as Record<string, unknown>);
  }
}
