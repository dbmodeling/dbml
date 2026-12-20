/** Processo real do `acp-bridge`: só no extension host Node (o bundle web não importa este arquivo). */
import { spawn } from 'node:child_process';
import type { BridgeProcess, BridgeSpawner } from './acpBridge.js';

/**
 * `shell: false` é fixo: o executável é o `dbml.exe`/`dbml` do pacote e os argumentos vão como estão,
 * sem passar por `cmd.exe` (CVE-2024-27980) nem por interpretação de shell.
 */
export const spawnBridgeProcess: BridgeSpawner = (command, args) => {
  const child = spawn(command, [...args], { shell: false, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
  // EPIPE no stdin (o filho morreu cedo) chega pelo `exit`/`error`.
  child.stdin.on('error', () => undefined);
  const process: BridgeProcess = {
    write: (text) => void child.stdin.write(text),
    endInput: () => void child.stdin.end(),
    kill: () => void child.kill(),
    onStdout: (listener) => void child.stdout.setEncoding('utf8').on('data', listener),
    onStderr: (listener) => void child.stderr.setEncoding('utf8').on('data', listener),
    onExit: (listener) => void child.on('exit', (code) => listener(code)),
    onError: (listener) => void child.on('error', listener),
  };
  return process;
};
