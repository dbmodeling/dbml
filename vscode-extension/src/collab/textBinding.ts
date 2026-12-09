/**
 * Liga o `Y.Text("dbml")` da sala ao `TextDocument` do VS Code nos dois sentidos, sem eco.
 *
 * - Local → Y.Text: cada mudança do documento vira um replace mínimo no Y.Text (origem local). Se um
 *   texto remoto já chegou ao Y.Text mas ainda não ao documento, a posição local é mapeada através
 *   dessa diferença pendente (digitação concorrente não se perde nem duplica).
 * - Remoto → documento: uma fila serializada (`RemoteEditQueue`) aplica o replace mínimo do documento
 *   para o Y.Text. O evento de mudança da própria edição é reconhecido (`applyingTarget`) e ignorado.
 * - Viewer: edição local é desfeita (o documento volta ao Y.Text) e o chamador é avisado.
 * - Quem entra (não-Host) só publica depois de hidratar: o primeiro texto remoto substitui o documento.
 * - EOL: o Y.Text é LF (o Host normaliza). Ao ler o documento o `\r` é removido (antes de comparar/publicar) e,
 *   ao aplicar no documento, offsets e texto são convertidos para o EOL dele (CRLF no Windows).
 *   Se o Y.Text ainda trouxer `\r\n` (sala de cliente antigo), os offsets de escrita voltam ao texto bruto.
 *
 * Não depende da API `vscode`: o documento e o Y.Text chegam por portas (testável headless).
 */
import { COLLAB_EOL, COLLAB_TIMING } from '../constants.js';
import { RemoteEditQueue, computeMinimalEdit, type TextReplaceRange } from '../remoteEditQueue.js';

/** O documento de texto do VS Code, visto pela ligação. */
export interface DocumentPort {
  getText(): string;
  /** Troca `[start, end)` por `insert`; `false` quando o editor recusa (ex.: versão mudou no meio). */
  replace(start: number, end: number, insert: string): Promise<boolean>;
  /** EOL do documento (`\n` ou `\r\n`); sem ele, é detectado pela primeira quebra de linha do texto. */
  eol?(): string;
}

/** Texto com EOL normalizado para LF (a forma canônica do Y.Text). */
export function normalizeEol(text: string): string {
  return text.replace(COLLAB_EOL.CRLF_RE, COLLAB_EOL.LF);
}

/** Offset em texto LF → offset no texto bruto do documento (cada `\r\n` conta 2 no bruto). */
function toRawOffset(raw: string, lfOffset: number): number {
  let lf = 0;
  let i = 0;
  while (i < raw.length && lf < lfOffset) {
    i += raw.startsWith(COLLAB_EOL.CRLF, i) ? COLLAB_EOL.CRLF.length : 1;
    lf += 1;
  }
  return i;
}

/** O `Y.Text` compartilhado (escritas sob a origem local do `CollabClient`). */
export interface SharedTextPort {
  read(): string;
  replace(start: number, end: number, insert: string): void;
  /** `false` para Viewer (e antes do `Welcome`). */
  canEdit(): boolean;
}

export interface TextBindingOptions {
  /** Host começa hidratado (ele semeia a sala); quem entra espera o primeiro texto remoto. */
  hydrated: boolean;
  /** Chamado quando uma edição local de Viewer é desfeita. */
  onReadOnlyEdit?: () => void;
}

/** Início de uma edição local, levado para as coordenadas do Y.Text através da diferença remota pendente. */
function mapStart(offset: number, remote: TextReplaceRange | null): number {
  if (!remote || offset <= remote.startOffset) return offset;
  if (offset >= remote.endOffset) return offset + remote.insertText.length - (remote.endOffset - remote.startOffset);
  // Dentro do trecho trocado pelo remoto: começa depois do texto remoto (não o apaga).
  return remote.startOffset + remote.insertText.length;
}

/** Fim de uma edição local nas coordenadas do Y.Text. */
function mapEnd(offset: number, remote: TextReplaceRange | null): number {
  if (!remote || offset <= remote.startOffset) return offset;
  if (offset >= remote.endOffset) return offset + remote.insertText.length - (remote.endOffset - remote.startOffset);
  return remote.startOffset;
}

export class TextBinding {
  private lastDocText: string;
  /** Texto que a fila está aplicando agora: o evento de mudança com este conteúdo é nosso. */
  private applyingTarget: string | null = null;
  private hydrated: boolean;
  private readonly queue = new RemoteEditQueue();
  private pending: Promise<void> | null = null;
  private disposed = false;

  constructor(
    private readonly doc: DocumentPort,
    private readonly shared: SharedTextPort,
    private readonly options: TextBindingOptions
  ) {
    this.lastDocText = this.docText();
    this.hydrated = options.hydrated;
  }

  /** Texto do documento em LF. */
  private docText(): string {
    return normalizeEol(this.doc.getText());
  }

  /** Texto do Y.Text em LF (defesa contra peers que gravaram CRLF). */
  private sharedText(): string {
    return normalizeEol(this.shared.read());
  }

  /** `true` enquanto a fila aplica texto remoto no documento. */
  get isApplying(): boolean {
    return this.queue.isApplying;
  }

  /** Evento `onDidChangeTextDocument` deste documento (o VS Code já aplicou a mudança). */
  handleDocumentChange(): void {
    if (this.disposed) return;
    const next = this.docText();
    if (next === this.lastDocText) return;
    if (this.applyingTarget !== null && next === this.applyingTarget) {
      this.lastDocText = next;
      return;
    }
    const base = this.lastDocText;
    this.lastDocText = next;
    if (!this.hydrated) return;
    if (!this.shared.canEdit()) {
      this.options.onReadOnlyEdit?.();
      void this.scheduleFlush();
      return;
    }
    const local = computeMinimalEdit(base, next);
    if (!local) return;
    const remote = computeMinimalEdit(base, this.sharedText());
    const start = mapStart(local.startOffset, remote);
    const end = local.endOffset === local.startOffset ? start : Math.max(start, mapEnd(local.endOffset, remote));
    // O Y.Text deveria ser LF, mas uma sala hospedada por cliente antigo pode ter `\r\n`: os offsets
    // (calculados sobre o texto normalizado) voltam para o Y.Text real antes de escrever.
    const sharedRaw = this.shared.read();
    const rawStart = toRawOffset(sharedRaw, start);
    const rawEnd = end === start ? rawStart : toRawOffset(sharedRaw, end);
    this.shared.replace(rawStart, rawEnd, local.insertText);
    // Ainda há texto remoto a levar ao documento.
    if (remote) void this.scheduleFlush();
  }

  /** O Y.Text mudou por atualização remota (inclui a hidratação de quem entra). */
  handleRemoteChange(): void {
    if (this.disposed) return;
    this.hydrated = true;
    void this.scheduleFlush();
  }

  /** Resolve quando não há mais texto remoto pendente de aplicar (testes e encerramento). */
  async idle(): Promise<void> {
    while (this.pending) await this.pending;
  }

  dispose(): void {
    this.disposed = true;
  }

  private scheduleFlush(): Promise<void> {
    if (this.pending) return this.pending;
    const run = this.queue.enqueue(() => this.flush()).finally(() => {
      if (this.pending === run) this.pending = null;
    });
    this.pending = run;
    return run;
  }

  /** Leva o documento ao conteúdo atual do Y.Text (com novas tentativas se o editor recusar). */
  private async flush(): Promise<void> {
    // Teto de passadas (sucesso ou recusa): um editor que normaliza o texto (ex.: EOL CRLF) nunca
    // chega byte a byte ao Y.Text, e isso não pode virar laço infinito.
    for (let pass = 0; !this.disposed && pass < COLLAB_TIMING.MAX_TEXT_FLUSH_ATTEMPTS; pass += 1) {
      // Alguma mudança local ainda não vista (evento atrasado): publica antes de comparar.
      if (this.docText() !== this.lastDocText) this.handleDocumentChange();
      const target = this.sharedText();
      const raw = this.doc.getText();
      const diff = computeMinimalEdit(normalizeEol(raw), target);
      if (!diff) return;
      const eol = this.doc.eol?.() ?? (raw.includes(COLLAB_EOL.CRLF) ? COLLAB_EOL.CRLF : COLLAB_EOL.LF);
      const start = toRawOffset(raw, diff.startOffset);
      const end = toRawOffset(raw, diff.endOffset);
      const insert = eol === COLLAB_EOL.LF ? diff.insertText : diff.insertText.replaceAll(COLLAB_EOL.LF, eol);
      this.applyingTarget = target;
      try {
        await this.doc.replace(start, end, insert);
      } finally {
        this.applyingTarget = null;
      }
      // O evento da própria edição pode chegar depois: marca o texto como já sincronizado.
      if (this.docText() === target) this.lastDocText = target;
    }
  }
}
