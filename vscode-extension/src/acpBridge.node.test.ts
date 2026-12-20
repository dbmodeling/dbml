import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const spawnMock = vi.hoisted(() => vi.fn());
vi.mock('node:child_process', () => ({ spawn: spawnMock }));

import { spawnBridgeProcess } from './acpBridge.node.js';

class FakeChild extends EventEmitter {
  stdin = new PassThrough();
  stdout = new PassThrough();
  stderr = new PassThrough();
  kill = vi.fn();
}

describe('spawnBridgeProcess', () => {
  let child: FakeChild;
  beforeEach(() => {
    child = new FakeChild();
    spawnMock.mockReset().mockReturnValue(child);
  });

  it('inicia sem shell, com os argumentos como estão e sem janela no Windows', () => {
    spawnBridgeProcess('C:\\ext\\bin\\win32-x64\\dbml.exe', ['acp-bridge', '--root', 'C:\\meu projeto; calc']);
    const [command, args, options] = spawnMock.mock.calls[0];
    expect(command).toBe('C:\\ext\\bin\\win32-x64\\dbml.exe');
    expect(args).toEqual(['acp-bridge', '--root', 'C:\\meu projeto; calc']);
    expect(options.shell).toBe(false);
    expect(options.windowsHide).toBe(true);
  });

  it('liga stdout, stderr, exit e error aos ouvintes e escreve no stdin', async () => {
    const proc = spawnBridgeProcess('dbml', []);
    const out: string[] = [];
    const err: string[] = [];
    const exits: Array<number | null> = [];
    const errors: string[] = [];
    proc.onStdout((c) => void out.push(c));
    proc.onStderr((c) => void err.push(c));
    proc.onExit((code) => void exits.push(code));
    proc.onError((e) => void errors.push(e.message));
    child.stdout.write('a');
    child.stderr.write('b');
    child.emit('exit', 2);
    child.emit('error', new Error('boom'));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect([out, err, exits, errors]).toEqual([['a'], ['b'], [2], ['boom']]);
    const seen: string[] = [];
    child.stdin.on('data', (c: Buffer) => void seen.push(c.toString()));
    proc.write('linha\n');
    proc.endInput();
    proc.kill();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(seen.join('')).toBe('linha\n');
    expect(child.kill).toHaveBeenCalled();
  });
});
