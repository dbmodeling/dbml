import { describe, expect, it } from 'vitest';
import { TextBinding, type DocumentPort, type SharedTextPort } from './textBinding.js';

/** Documento falso: `replace` aplica e dispara o evento de mudança como o VS Code (antes de resolver). */
class FakeDocument implements DocumentPort {
  listener: (() => void) | null = null;
  /** Quantas próximas edições o editor recusa (versão mudou no meio). */
  rejectNext = 0;
  replaceCalls = 0;
  constructor(public text: string) {}
  getText(): string {
    return this.text;
  }
  async replace(start: number, end: number, insert: string): Promise<boolean> {
    this.replaceCalls += 1;
    if (this.rejectNext > 0) {
      this.rejectNext -= 1;
      return false;
    }
    this.text = this.text.slice(0, start) + insert + this.text.slice(end);
    this.listener?.();
    return true;
  }
  /** Simula o usuário digitando. */
  type(start: number, end: number, insert: string): void {
    this.text = this.text.slice(0, start) + insert + this.text.slice(end);
    this.listener?.();
  }
}

class FakeShared implements SharedTextPort {
  editable = true;
  localWrites = 0;
  constructor(public value: string) {}
  read(): string {
    return this.value;
  }
  replace(start: number, end: number, insert: string): void {
    this.localWrites += 1;
    this.value = this.value.slice(0, start) + insert + this.value.slice(end);
  }
  canEdit(): boolean {
    return this.editable;
  }
  /** Simula uma atualização remota já aplicada ao Y.Text. */
  remote(start: number, end: number, insert: string): void {
    this.value = this.value.slice(0, start) + insert + this.value.slice(end);
  }
}

function bind(docText: string, sharedText: string, opts: { hydrated: boolean; onReadOnlyEdit?: () => void }) {
  const doc = new FakeDocument(docText);
  const shared = new FakeShared(sharedText);
  const binding = new TextBinding(doc, shared, opts);
  doc.listener = () => binding.handleDocumentChange();
  return { doc, shared, binding };
}

describe('TextBinding (Y.Text ↔ TextDocument)', () => {
  it('edição local vai para o Y.Text uma vez, sem eco', async () => {
    const { doc, shared, binding } = bind('Table a {}', 'Table a {}', { hydrated: true });
    doc.type(9, 9, ' id int ');
    expect(shared.value).toBe('Table a { id int }');
    await binding.idle();
    expect(shared.localWrites).toBe(1);
    expect(doc.replaceCalls).toBe(0);
  });

  it('texto remoto chega ao documento e o próprio evento não volta como edição local', async () => {
    const { doc, shared, binding } = bind('abc', 'abc', { hydrated: true });
    shared.remote(3, 3, 'XYZ');
    binding.handleRemoteChange();
    await binding.idle();
    expect(doc.text).toBe('abcXYZ');
    expect(shared.localWrites).toBe(0);
  });

  it('digitação concorrente: tecla local antes do remoto ser aplicado converge sem perder nada', async () => {
    const { doc, shared, binding } = bind('hello world', 'hello world', { hydrated: true });
    // Remoto inseriu no fim, mas o documento ainda não recebeu.
    shared.remote(11, 11, '!!!');
    // Usuário digita no início antes do flush.
    doc.type(0, 0, '> ');
    expect(shared.value).toBe('> hello world!!!');
    binding.handleRemoteChange();
    await binding.idle();
    expect(doc.text).toBe('> hello world!!!');
    expect(shared.value).toBe(doc.text);
  });

  it('edição local depois da região remota é mapeada para a posição certa', async () => {
    const { doc, shared, binding } = bind('aaaa bbbb', 'aaaa bbbb', { hydrated: true });
    shared.remote(0, 0, 'XX');
    doc.type(9, 9, 'C');
    expect(shared.value).toBe('XXaaaa bbbbC');
    binding.handleRemoteChange();
    await binding.idle();
    expect(doc.text).toBe('XXaaaa bbbbC');
  });

  it('editor recusa a edição (versão mudou): tenta de novo até convergir', async () => {
    const { doc, shared, binding } = bind('x', 'x', { hydrated: true });
    shared.remote(1, 1, 'y');
    doc.rejectNext = 2;
    binding.handleRemoteChange();
    await binding.idle();
    expect(doc.text).toBe('xy');
    expect(doc.replaceCalls).toBe(3);
  });

  it('Viewer: edição local é revertida ao conteúdo do Y.Text e avisa', async () => {
    let warned = 0;
    const { doc, shared, binding } = bind('Table a {}', 'Table a {}', {
      hydrated: true,
      onReadOnlyEdit: () => {
        warned += 1;
      },
    });
    shared.editable = false;
    doc.type(0, 0, 'oops ');
    await binding.idle();
    expect(doc.text).toBe('Table a {}');
    expect(shared.value).toBe('Table a {}');
    expect(shared.localWrites).toBe(0);
    expect(warned).toBe(1);
  });

  it('quem entra só publica depois de hidratar; a hidratação substitui o documento', async () => {
    const { doc, shared, binding } = bind('conteúdo local antigo', '', { hydrated: false });
    doc.type(0, 0, 'x');
    expect(shared.value).toBe('');
    shared.remote(0, 0, 'Table host {}');
    binding.handleRemoteChange();
    await binding.idle();
    expect(doc.text).toBe('Table host {}');
    doc.type(13, 13, '\n');
    expect(shared.value).toBe('Table host {}\n');
  });

  describe('EOL CRLF', () => {
    it('documento CRLF ligado a Y.Text LF: edição local publica só LF', async () => {
      const { doc, shared, binding } = bind('Table a {\r\n}', 'Table a {\n}', { hydrated: true });
      // Digita no meio da linha 1 (offset bruto 9 = antes do \r).
      doc.type(9, 9, ' id int ');
      expect(shared.value).toBe('Table a { id int \n}');
      expect(shared.value).not.toContain('\r');
      await binding.idle();
      expect(shared.localWrites).toBe(1);
    });

    it('normalização de EOL pelo editor (CRLF → LF) não vira edição local', async () => {
      const { doc, shared, binding } = bind('a\r\nb', 'a\nb', { hydrated: true });
      doc.type(0, 4, 'a\nb');
      await binding.idle();
      expect(shared.localWrites).toBe(0);
      expect(shared.value).toBe('a\nb');
    });

    it('texto remoto com quebra de linha é aplicado como CRLF no documento, com offsets corretos', async () => {
      const { doc, shared, binding } = bind('a\r\nb\r\nc', 'a\nb\nc', { hydrated: true });
      shared.remote(4, 4, 'X\nY');
      binding.handleRemoteChange();
      await binding.idle();
      expect(doc.text).toBe('a\r\nb\r\nX\r\nYc');
      expect(shared.value).toBe('a\nb\nX\nYc');
      expect(shared.localWrites).toBe(0);
    });

    it('Y.Text com CRLF (cliente antigo): offsets de escrita são calculados sobre o texto bruto', async () => {
      const { doc, shared, binding } = bind('a\nb\nc', 'a\r\nb\r\nc', { hydrated: true });
      doc.type(4, 4, 'X');
      expect(shared.value).toBe('a\r\nb\r\nXc');
      await binding.idle();
      expect(shared.localWrites).toBe(1);
    });

    it('Y.Text com CRLF: apagar uma quebra de linha remove o \\r\\n inteiro', async () => {
      const { doc, shared, binding } = bind('a\nb', 'a\r\nb', { hydrated: true });
      doc.type(1, 2, '');
      expect(shared.value).toBe('ab');
      await binding.idle();
    });

    it('Y.Text com \\r vindo de outro peer não gera laço nem eco', async () => {
      const { doc, binding } = bind('a\nb', 'a\r\nb', { hydrated: true });
      binding.handleRemoteChange();
      await binding.idle();
      expect(doc.text).toBe('a\nb');
      expect(doc.replaceCalls).toBe(0);
    });
  });
});
