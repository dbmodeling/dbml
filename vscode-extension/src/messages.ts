/**
 * Validação das mensagens vindas da Webview do diagrama (`DiagramToHost`).
 * A Webview roda em um contexto menos confiável que o host da extensão: nada é usado antes
 * de checar tipo e formato. Comandos legados do workbench antigo são rejeitados como desconhecidos.
 */
import {
  DIAGRAM_COMMAND,
  parseExportData,
  parseOutline,
  parsePresence,
  parseSelection,
  parseStatus,
  type DiagnosticMessage,
  type DiagramCommand,
  type DiagramToHost,
  type PatchMessage,
  type Position,
  type Range,
} from '../shared/protocol.js';

export type { DiagnosticMessage, DiagramToHost, PatchMessage, Position, Range };

export type WebviewMessage = DiagramToHost;

export type ParseResult =
  | { ok: true; message: DiagramToHost }
  | { ok: false; reason: string; command?: string; id?: number };

const MAX_DIAGNOSTICS = 2000;
/** Teto de chaves em `save_layout.moved` (auto-layout de um esquema grande). */
const MAX_MOVED_KEYS = 10_000;
/** Teto do texto de `clipboard_write` (DBML de um esquema inteiro cabe com folga). */
const MAX_CLIPBOARD_CHARS = 16 * 1024 * 1024;
const DIAGRAM_COMMANDS: readonly string[] = Object.values(DIAGRAM_COMMAND) satisfies DiagramCommand[];

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isString = (v: unknown): v is string => typeof v === 'string';
const isIndex = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0;

function isPosition(v: unknown): v is Position {
  return isRecord(v) && isIndex(v.line) && isIndex(v.character);
}

function isRange(v: unknown): v is Range {
  return isRecord(v) && isPosition(v.start) && isPosition(v.end);
}

function isPatch(v: unknown): v is PatchMessage {
  return isRecord(v) && isRange(v.range) && isString(v.new_text) && isString(v.expected_source);
}

function isDiagnostic(v: unknown): v is DiagnosticMessage {
  return isRecord(v) && isString(v.severity) && isString(v.message) && isRange(v.range);
}

function isSafeFilename(v: unknown): v is string {
  return isString(v) && v.length > 0 && v.length <= 200 && !/[\\/\0]/.test(v) && v !== '.' && v !== '..';
}

/**
 * Valida uma mensagem do diagrama (`DiagramToHost`). Comandos fora do contrato voltam como
 * desconhecidos (o host os registra no canal de saída em vez de lançar exceção).
 */
export function parseDiagramMessage(raw: unknown): ParseResult {
  if (!isRecord(raw)) return { ok: false, reason: 'message is not an object' };
  const command = raw.command;
  if (!isString(command)) return { ok: false, reason: 'missing command' };
  if (!DIAGRAM_COMMANDS.includes(command)) return { ok: false, reason: `unknown command: ${command}`, command };
  if (raw.id !== undefined && !(typeof raw.id === 'number' && Number.isFinite(raw.id))) {
    return { ok: false, reason: 'invalid id', command };
  }
  const id = raw.id as number | undefined;
  const invalid = (reason: string): ParseResult => ({ ok: false, reason: `${command}: ${reason}`, command, id });

  switch (command) {
    case DIAGRAM_COMMAND.READY:
    case DIAGRAM_COMMAND.CLIPBOARD_READ:
    case DIAGRAM_COMMAND.IMPORT_SQL:
    case DIAGRAM_COMMAND.NEW_TABLE:
    case DIAGRAM_COMMAND.FOLLOW_STOPPED:
      return { ok: true, message: { command, id } };
    case DIAGRAM_COMMAND.CLIPBOARD_WRITE:
      return isString(raw.text) && raw.text.length <= MAX_CLIPBOARD_CHARS
        ? { ok: true, message: { command, id, text: raw.text } }
        : invalid('invalid text');
    case DIAGRAM_COMMAND.PRESENCE: {
      const presence = parsePresence(raw);
      return presence ? { ok: true, message: { command, id, ...presence } } : invalid('invalid presence');
    }
    case DIAGRAM_COMMAND.APPLY_PATCH:
      if (!isIndex(raw.base_version)) return invalid('invalid base_version');
      return isPatch(raw.patch)
        ? { ok: true, message: { command, id, base_version: raw.base_version, patch: raw.patch } }
        : invalid('invalid patch');
    case DIAGRAM_COMMAND.SAVE_LAYOUT: {
      if (!isRecord(raw.layout)) return invalid('invalid layout');
      if (raw.moved === undefined) return { ok: true, message: { command, id, layout: raw.layout } };
      return Array.isArray(raw.moved) && raw.moved.length <= MAX_MOVED_KEYS && raw.moved.every(isString)
        ? { ok: true, message: { command, id, layout: raw.layout, moved: raw.moved } }
        : invalid('invalid moved');
    }
    case DIAGRAM_COMMAND.DIAGNOSTICS:
      return Array.isArray(raw.diagnostics) && raw.diagnostics.length <= MAX_DIAGNOSTICS && raw.diagnostics.every(isDiagnostic)
        ? { ok: true, message: { command, id, diagnostics: raw.diagnostics } }
        : invalid('invalid diagnostics');
    case DIAGRAM_COMMAND.OUTLINE: {
      const outline = parseOutline(raw);
      return outline ? { ok: true, message: { command, id, ...outline } } : invalid('invalid outline');
    }
    case DIAGRAM_COMMAND.SELECTION_CHANGED: {
      const selection = parseSelection(raw.selection);
      return selection === undefined ? invalid('invalid selection') : { ok: true, message: { command, id, selection } };
    }
    case DIAGRAM_COMMAND.STATUS: {
      const status = parseStatus(raw);
      return status ? { ok: true, message: { command, id, ...status } } : invalid('invalid status');
    }
    case DIAGRAM_COMMAND.EXPORT_FILE:
      if (!isSafeFilename(raw.filename)) return invalid('invalid filename');
      if (!isString(raw.content) || typeof raw.isBinary !== 'boolean') return invalid('invalid content');
      return { ok: true, message: { command, id, filename: raw.filename, content: raw.content, isBinary: raw.isBinary } };
    case DIAGRAM_COMMAND.EXPORT_DATA: {
      const body = parseExportData(raw);
      return body && typeof id === 'number' ? { ok: true, message: { command, id, ...body } } : invalid('invalid export data');
    }
    default:
      return { ok: false, reason: `unknown command: ${command}`, command, id };
  }
}
