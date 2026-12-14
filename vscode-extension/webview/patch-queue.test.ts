import { describe, expect, it, vi } from 'vitest';
import { DIAGRAM_COMMAND } from '../shared/protocol.js';
import { addEnum, addTable } from './commands.js';
import { PatchQueue } from './patch-queue.js';
import { fakeParser } from './test/fakeParser.js';

function setup(source = 'Table a {}') {
  const { parser } = fakeParser();
  const state = { source, version: 1 };
  const posted: any[] = [];
  const applied = vi.fn();
  const failed = vi.fn();
  const queue = new PatchQueue({
    apply: (src, cmd) => parser.apply_command(src, cmd),
    state: {
      read: () => ({ ...state }),
      write: (next) => Object.assign(state, next),
    },
    post: (m) => posted.push(m),
    onApplied: applied,
    onError: failed,
  });
  return { queue, state, posted, applied, failed };
}

describe('PatchQueue', () => {
  it('envia o patch do núcleo com a versão e o texto base', () => {
    const { queue, posted } = setup();
    queue.submit({ command: addTable() });
    expect(posted).toHaveLength(1);
    expect(posted[0]).toMatchObject({
      command: DIAGRAM_COMMAND.APPLY_PATCH,
      base_version: 1,
      patch: { new_text: '\nTable new_table_2 {}', expected_source: 'Table a {}' },
    });
    expect(typeof posted[0].id).toBe('number');
  });

  it('serializa: o segundo patch só sai depois do result do primeiro, sobre o texto novo', () => {
    const { queue, posted, state } = setup();
    queue.submit({ command: addTable() });
    queue.submit({ command: addEnum() });
    expect(posted).toHaveLength(1);

    expect(queue.handleResult({ id: posted[0].id, version: 2 })).toBe(true);
    expect(state).toEqual({ source: 'Table a {}\nTable new_table_2 {}', version: 2 });
    expect(posted).toHaveLength(2);
    expect(posted[1]).toMatchObject({ base_version: 2, patch: { expected_source: 'Table a {}\nTable new_table_2 {}' } });
  });

  it('result de erro mantém o estado, avisa e libera o próximo', () => {
    const { queue, posted, state, failed } = setup();
    queue.submit({ command: addTable() });
    queue.submit({ command: addEnum() });
    queue.handleResult({ id: posted[0].id, error: 'recusado' });
    expect(failed).toHaveBeenCalledWith('recusado');
    expect(state).toEqual({ source: 'Table a {}', version: 1 });
    expect(posted).toHaveLength(2);
    expect(posted[1].base_version).toBe(1);
  });

  it('chama o after com o patch aplicado e onApplied depois de gravar o estado', () => {
    const { queue, posted, applied } = setup();
    const after = vi.fn();
    queue.submit({ command: addTable(), after });
    queue.handleResult({ id: posted[0].id, version: 2 });
    expect(after).toHaveBeenCalledWith(expect.objectContaining({ created_table: 'new_table_2' }));
    expect(applied).toHaveBeenCalledTimes(1);
  });

  it('ignora result de outro id', () => {
    const { queue, posted } = setup();
    queue.submit({ command: addTable() });
    expect(queue.handleResult({ id: posted[0].id + 99, version: 2 })).toBe(false);
  });

  it('comando que o núcleo recusa não vai ao host e não trava a fila', () => {
    const { queue, posted, failed } = setup();
    queue.submit({ command: { action: 'inexistente', payload: {} } });
    expect(posted).toHaveLength(0);
    expect(failed).toHaveBeenCalledTimes(1);
    queue.submit({ command: addTable() });
    expect(posted).toHaveLength(1);
  });

  it('patch sem mudança (texto igual) é descartado', () => {
    const { queue, posted } = setup('Table a {}\nTable b {}');
    queue.submit({ command: { action: 'delete_tables', payload: { names: ['inexistente'] } } });
    expect(posted).toHaveLength(0);
  });

  it('onError do pedido recebe a recusa do núcleo no lugar do onError geral', () => {
    const { queue, posted, failed } = setup();
    const own = vi.fn();
    queue.submit({ command: { action: 'inexistente', payload: {} }, onError: own });
    expect(own).toHaveBeenCalledTimes(1);
    expect(failed).not.toHaveBeenCalled();
    expect(posted).toHaveLength(0);
  });

  it('onError do pedido também recebe o erro devolvido pelo host', () => {
    const { queue, posted, failed } = setup();
    const own = vi.fn();
    queue.submit({ command: addTable(), onError: own });
    queue.handleResult({ id: posted[0].id, error: 'versão velha' });
    expect(own).toHaveBeenCalledWith('versão velha');
    expect(failed).not.toHaveBeenCalled();
  });
});
