/**
 * Validação das mensagens vindas da Webview. A Webview é código que roda em um contexto
 * menos confiável que o host da extensão: nada é usado antes de checar tipo e formato.
 */
import {
  DIAGRAM_COMMAND,
  parseExportData,
  parseOutline,
  parseSelection,
  parseStatus,
  type DiagnosticMessage,
  type DiagramCommand,
  type DiagramToHost,
  type PatchMessage,
  type Position,
  type Range,
} from '../shared/protocol.js';
import { MAX_GUIDE_VERSION_LEN, TLS_MODES, WEBVIEW_COMMAND } from './constants.js';
import type { IntrospectRequest } from './introspect.js';

export type { DiagnosticMessage, PatchMessage, Position, Range };

/** Mensagens que só existem no protocolo novo (`DiagramToHost`); o workbench antigo nunca as envia. */
export type NativeOnlyMessage = Extract<
  DiagramToHost,
  {
    command:
      | typeof DIAGRAM_COMMAND.OUTLINE
      | typeof DIAGRAM_COMMAND.SELECTION_CHANGED
      | typeof DIAGRAM_COMMAND.STATUS
      | typeof DIAGRAM_COMMAND.EXPORT_DATA
      | typeof DIAGRAM_COMMAND.IMPORT_SQL;
  }
>;

export type WebviewMessage =
  | NativeOnlyMessage
  | { command: typeof DIAGRAM_COMMAND.READY | 'new_file' | 'check_cli' | typeof WEBVIEW_COMMAND.GIT_BASE; id?: number }
  | { command: typeof DIAGRAM_COMMAND.APPLY_PATCH; id?: number; base_version: number; patch: PatchMessage }
  | { command: 'save_document'; id?: number; base_version: number; expected_source: string }
  | { command: typeof DIAGRAM_COMMAND.SAVE_LAYOUT; id?: number; layout: Record<string, unknown> }
  | { command: typeof DIAGRAM_COMMAND.DIAGNOSTICS; id?: number; diagnostics: DiagnosticMessage[] }
  | { command: typeof DIAGRAM_COMMAND.EXPORT_FILE; id?: number; filename: string; content: string; isBinary: boolean }
  | { command: 'test_connection' | 'introspect'; id?: number; request: IntrospectRequest }
  | { command: 'open_file'; id?: number; path: string }
  | { command: 'save_session'; id?: number; session: Record<string, unknown> }
  | { command: 'save_guide_state'; id?: number; state: { onboardingDone: boolean; lastSeenVersion: string | null } }
  | { command: typeof WEBVIEW_COMMAND.ACP_COMMAND; id?: number; payload: Record<string, unknown> };

export type ParseResult =
  | { ok: true; message: WebviewMessage }
  | { ok: false; reason: string; command?: string; id?: number };

const MAX_DIAGNOSTICS = 10_000;
const MAX_FILENAME = 255;
const DIALECTS = ['postgres', 'mysql', 'sqlserver', 'sqlite'];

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
  return isString(v) && v.trim() !== '' && v.length <= MAX_FILENAME && !/[\\/\0]/.test(v) && v !== '.' && v !== '..';
}
function isIntrospectRequest(v: unknown): v is IntrospectRequest {
  return (
    isRecord(v) &&
    isString(v.dialect) &&
    DIALECTS.includes(v.dialect) &&
    isString(v.host) &&
    (v.port === null || (isIndex(v.port) && v.port <= 65535)) &&
    isString(v.database) &&
    isString(v.user) &&
    isString(v.password) &&
    isString(v.path) &&
    typeof v.trust_server_certificate === 'boolean' &&
    (v.tls === undefined || (isString(v.tls) && (TLS_MODES as readonly string[]).includes(v.tls))) &&
    Array.isArray(v.schemas) &&
    v.schemas.every(isString)
  );
}

export function parseWebviewMessage(raw: unknown): ParseResult {
  if (!isRecord(raw)) return { ok: false, reason: 'message is not an object' };
  const command = raw.command;
  if (!isString(command)) return { ok: false, reason: 'missing command' };
  if (raw.id !== undefined && !(typeof raw.id === 'number' && Number.isFinite(raw.id))) {
    return { ok: false, reason: 'invalid id', command };
  }
  const id = raw.id as number | undefined;
  const invalid = (reason: string): ParseResult => ({ ok: false, reason: `${command}: ${reason}`, command, id });

  switch (command) {
    case DIAGRAM_COMMAND.READY:
    case 'new_file':
    case 'check_cli':
    case WEBVIEW_COMMAND.GIT_BASE:
      return { ok: true, message: { command, id } };
    case DIAGRAM_COMMAND.APPLY_PATCH:
      if (!isIndex(raw.base_version)) return invalid('invalid base_version');
      return isPatch(raw.patch)
        ? { ok: true, message: { command, id, base_version: raw.base_version, patch: raw.patch } }
        : invalid('invalid patch');
    case 'save_document':
      if (!isIndex(raw.base_version)) return invalid('invalid base_version');
      return isString(raw.expected_source)
        ? { ok: true, message: { command, id, base_version: raw.base_version, expected_source: raw.expected_source } }
        : invalid('invalid expected_source');
    case DIAGRAM_COMMAND.SAVE_LAYOUT:
      return isRecord(raw.layout) ? { ok: true, message: { command, id, layout: raw.layout } } : invalid('invalid layout');
    case DIAGRAM_COMMAND.DIAGNOSTICS:
      return Array.isArray(raw.diagnostics) && raw.diagnostics.length <= MAX_DIAGNOSTICS && raw.diagnostics.every(isDiagnostic)
        ? { ok: true, message: { command, id, diagnostics: raw.diagnostics } }
        : invalid('invalid diagnostics');
    case DIAGRAM_COMMAND.EXPORT_FILE:
      if (!isSafeFilename(raw.filename)) return invalid('invalid filename');
      if (!isString(raw.content) || typeof raw.isBinary !== 'boolean') return invalid('invalid content');
      return { ok: true, message: { command, id, filename: raw.filename, content: raw.content, isBinary: raw.isBinary } };
    case 'test_connection':
    case 'introspect':
      return isIntrospectRequest(raw.request)
        ? { ok: true, message: { command, id, request: raw.request } }
        : invalid('invalid request');
    case 'open_file':
      return isString(raw.path) && raw.path !== '' ? { ok: true, message: { command, id, path: raw.path } } : invalid('invalid path');
    case 'save_session':
      return isRecord(raw.session) ? { ok: true, message: { command, id, session: raw.session } } : invalid('invalid session');
    case WEBVIEW_COMMAND.SAVE_GUIDE_STATE: {
      if (!isRecord(raw.state)) return invalid('invalid state');
      if (typeof raw.state.onboardingDone !== 'boolean') return invalid('invalid onboardingDone');
      const v = raw.state.lastSeenVersion;
      if (v !== null && !(isString(v) && v.length <= MAX_GUIDE_VERSION_LEN)) return invalid('invalid lastSeenVersion');
      return {
        ok: true,
        message: { command, id, state: { onboardingDone: raw.state.onboardingDone, lastSeenVersion: v } },
      };
    }
    case WEBVIEW_COMMAND.ACP_COMMAND: {
      if (!isRecord(raw.payload) || !isString(raw.payload.type)) {
        return invalid('invalid acp payload');
      }
      return { ok: true, message: { command, id, payload: raw.payload } };
    }
    default:
      return { ok: false, reason: `unknown command: ${command}`, command, id };
  }
}

/** Comandos aceitos no modo NATIVE (`DiagramToHost`); qualquer outro é desconhecido. */
const DIAGRAM_COMMANDS: readonly string[] = Object.values(DIAGRAM_COMMAND) satisfies DiagramCommand[];

/**
 * Valida uma mensagem do diagrama novo. Comandos fora de `DiagramToHost` voltam como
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
    case DIAGRAM_COMMAND.EXPORT_DATA: {
      const body = parseExportData(raw);
      return body && typeof id === 'number' ? { ok: true, message: { command, id, ...body } } : invalid('invalid export data');
    }
    case DIAGRAM_COMMAND.IMPORT_SQL:
      return { ok: true, message: { command, id } };
    default:
      return parseWebviewMessage(raw);
  }
}
