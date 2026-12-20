/** Constantes da view do agente (classes, atributos, ações e métricas). */

export const AGENT_CLS = {
  ROOT: 'agent',
  HEADER: 'agent-header',
  PICKER: 'agent-picker',
  SELECT: 'agent-select',
  BUTTON: 'agent-button',
  BUTTON_PRIMARY: 'agent-button-primary',
  STATUS: 'agent-status',
  BANNER: 'agent-banner',
  WARNING: 'agent-warning',
  PLAN: 'agent-plan',
  PLAN_TITLE: 'agent-plan-title',
  PLAN_ENTRY: 'agent-plan-entry',
  TRANSCRIPT: 'agent-transcript',
  MESSAGE: 'agent-message',
  TOOL_DIFF: 'agent-tool-diff',
  PERMISSION: 'agent-permission',
  PERMISSION_ACTIONS: 'agent-permission-actions',
  AUTH: 'agent-auth',
  SUGGESTIONS: 'agent-suggestions',
  SUGGESTION: 'agent-suggestion',
  COMPOSER: 'agent-composer',
  INPUT: 'agent-input',
  ACTIONS: 'agent-actions',
} as const;

/** Prefixo da classe por papel da mensagem (`agent-message-assistant`...). */
export const AGENT_MESSAGE_CLASS_PREFIX = 'agent-message-';

export const AGENT_ATTR = {
  ACTION: 'data-agent-action',
  AGENT_ID: 'data-agent-id',
  REQUEST_ID: 'data-request-id',
  OPTION_ID: 'data-option-id',
  METHOD_ID: 'data-method-id',
  COMMAND_NAME: 'data-command-name',
  ROLE: 'data-role',
} as const;

export const AGENT_ACTION = {
  CONNECT: 'connect',
  DISCONNECT: 'disconnect',
  REFRESH: 'refresh',
  SEND: 'send',
  CANCEL: 'cancel',
  AUTHENTICATE: 'authenticate',
  PERMISSION: 'permission',
  DENY: 'deny',
  SUGGEST: 'suggest',
} as const;

/** Glifos do plano por status do ACP (texto: os codicons não vão no pacote da view). */
export const PLAN_GLYPH: Readonly<Record<string, string>> = {
  pending: '○',
  in_progress: '◐',
  completed: '●',
};
export const PLAN_GLYPH_FALLBACK = '○';

export const AGENT_KEY = { ENTER: 'Enter' } as const;
export const SLASH = '/';
export const INPUT_ROWS = 3;

export const AGENT_METRICS = {
  GAP: 8,
  GAP_SM: 4,
  PAD: 8,
  RADIUS: 3,
  BORDER_W: 1,
  FONT_SM: 11,
  MAX_SUGGESTIONS: 8,
} as const;
