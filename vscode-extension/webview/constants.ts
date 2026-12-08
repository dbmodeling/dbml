/**
 * Constantes do componente de webview (sem strings/números mágicos no código).
 */

export const LOADING_TEXT = 'Carregando…';
export const PLACEHOLDER_TAG = 'div';
export const ATTR_ROLE = 'role';
export const ROLE_STATUS = 'status';
export const ATTR_CLASS = 'class';
export const WINDOW_MESSAGE_EVENT = 'message';
export const STYLE_TAG = 'style';

/** Classes que o VS Code põe no `<body>` do webview conforme o tema ativo. */
export const BODY_CLASS = {
  LIGHT: 'vscode-light',
  DARK: 'vscode-dark',
  HIGH_CONTRAST: 'vscode-high-contrast',
  HIGH_CONTRAST_LIGHT: 'vscode-high-contrast-light',
} as const;
