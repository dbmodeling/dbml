/** Textos da view do agente: pt-BR é a referência das chaves; os outros idiomas caem em inglês. */

export interface AgentText {
  AGENT: string;
  NO_AGENTS: string;
  REFRESH: string;
  CONNECT: string;
  RETRY: string;
  DISCONNECT: string;
  CANCEL: string;
  SEND: string;
  PLACEHOLDER: string;
  PLAN: string;
  PERMISSION: string;
  DENY: string;
  AUTH: string;
  UNTRUSTED: string;
  NO_BINARY: string;
  DOWNLOAD_CLI: string;
  NO_DOCUMENT: string;
  CONTEXT_NOT_RESTORED: string;
  NOT_INSTALLED: string;
  INSTALLING: string;
  STATE_DISCONNECTED: string;
  STATE_CONNECTING: string;
  STATE_READY: string;
  STATE_BUSY: string;
  diffSummary(path: string, added: number, removed: number): string;
}

export const AGENT_TEXT_PT: AgentText = {
  AGENT: 'Agente',
  NO_AGENTS: 'Nenhum agente listado ainda',
  REFRESH: 'Atualizar lista',
  CONNECT: 'Conectar',
  RETRY: 'Tentar de novo',
  DISCONNECT: 'Desconectar',
  CANCEL: 'Cancelar',
  SEND: 'Enviar',
  PLACEHOLDER: 'Pergunte sobre este esquema… (Enter envia, Shift+Enter quebra a linha)',
  PLAN: 'Plano',
  PERMISSION: 'Permissão necessária:',
  DENY: 'Negar',
  AUTH: 'O agente pede login:',
  UNTRUSTED: 'Agentes só rodam em um workspace confiável. Confie neste workspace para usar um agente.',
  NO_BINARY:
    'Falta a CLI `dbml`: ela não está no PATH. Instale o DB Modeling Desktop (que inclui o `dbml`) ou baixe a CLI avulsa na página da release mais recente e deixe o `dbml` no PATH.',
  DOWNLOAD_CLI: 'Baixar a CLI',
  NO_DOCUMENT: 'Abra um arquivo .dbml salvo em disco para usar um agente.',
  CONTEXT_NOT_RESTORED: 'Este agente não retomou o contexto: a conversa acima é só o histórico salvo e ele não se lembra dela.',
  NOT_INSTALLED: 'baixar',
  INSTALLING: 'Instalando',
  STATE_DISCONNECTED: 'Desconectado',
  STATE_CONNECTING: 'Conectando…',
  STATE_READY: 'Pronto',
  STATE_BUSY: 'Trabalhando…',
  diffSummary: (path, added, removed) => `${path} +${added} −${removed}`,
};

export const AGENT_TEXT_EN: AgentText = {
  AGENT: 'Agent',
  NO_AGENTS: 'No agents listed yet',
  REFRESH: 'Refresh list',
  CONNECT: 'Connect',
  RETRY: 'Try again',
  DISCONNECT: 'Disconnect',
  CANCEL: 'Cancel',
  SEND: 'Send',
  PLACEHOLDER: 'Ask about this schema… (Enter to send, Shift+Enter for a new line)',
  PLAN: 'Plan',
  PERMISSION: 'Permission required:',
  DENY: 'Deny',
  AUTH: 'The agent needs you to log in:',
  UNTRUSTED: 'Agents only run in a trusted workspace. Trust this workspace to use an agent.',
  NO_BINARY:
    'The `dbml` CLI is missing: it is not on the PATH. Install DB Modeling Desktop (it includes `dbml`) or download the standalone CLI from the latest release page and keep `dbml` on your PATH.',
  DOWNLOAD_CLI: 'Download the CLI',
  NO_DOCUMENT: 'Open a .dbml file saved on disk to use an agent.',
  CONTEXT_NOT_RESTORED: 'This agent did not resume the context: the conversation above is only the saved history and it does not remember it.',
  NOT_INSTALLED: 'download',
  INSTALLING: 'Installing',
  STATE_DISCONNECTED: 'Disconnected',
  STATE_CONNECTING: 'Connecting…',
  STATE_READY: 'Ready',
  STATE_BUSY: 'Working…',
  diffSummary: (path, added, removed) => `${path} +${added} −${removed}`,
};

const PORTUGUESE = 'pt';

export function agentTextFor(lang: string): AgentText {
  return lang.toLowerCase().startsWith(PORTUGUESE) ? AGENT_TEXT_PT : AGENT_TEXT_EN;
}
