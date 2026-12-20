/**
 * Persistência local (localStorage) do painel ACP: último perfil customizado e sessões salvas.
 * Falhas de storage (cota, sandbox) são ignoradas: o painel segue funcionando só em memória.
 */

import type { AcpChatEntry, AgentProfile } from '../acp-protocol';
import { ACP_MAX_SAVED_SESSIONS, ACP_SESSIONS_STORAGE_KEY, ACP_STORAGE_KEY } from '../constants';

export interface StoredProfile {
  command: string;
  args: string;
  label?: string;
}

export interface SavedWebSession {
  id: string;
  title: string;
  profile: AgentProfile;
  updatedAt: number;
  messages: AcpChatEntry[];
  /** Id que o agente deu à conversa (`session/new`), para retomá-la com `session/load`. */
  agentSessionId?: string;
  /** Id do agente no catálogo (`AgentProfile.id`); ausente em histórico antigo. */
  agentId?: string;
}

const EMPTY_PROFILE = (): StoredProfile => ({ command: '', args: '' });

export class AgentSessionStore {
  /** Sessões salvas, da mais recente para a mais antiga. */
  public sessions: SavedWebSession[] = AgentSessionStore.loadSessions();
  /** Último perfil usado no formulário "Custom ACP Agent". */
  public profile: StoredProfile = AgentSessionStore.loadProfile();

  /** Guarda o perfil (memória + storage). */
  public saveProfile(profile: StoredProfile): void {
    this.profile = profile;
    try {
      window.localStorage.setItem(ACP_STORAGE_KEY, JSON.stringify(profile));
    } catch {
      // Ignore storage quota or sandbox restrictions.
    }
  }

  /** Coloca `session` no topo (substituindo a de mesmo `id`) e persiste. */
  public upsert(session: SavedWebSession): void {
    this.sessions = [session, ...this.sessions.filter((s) => s.id !== session.id)].slice(0, ACP_MAX_SAVED_SESSIONS);
    this.persist();
  }

  public delete(sessionId: string): void {
    this.sessions = this.sessions.filter((s) => s.id !== sessionId);
    this.persist();
  }

  public find(sessionId: string | undefined): SavedWebSession | undefined {
    return this.sessions.find((s) => s.id === sessionId);
  }

  private persist(): void {
    try {
      window.localStorage.setItem(ACP_SESSIONS_STORAGE_KEY, JSON.stringify(this.sessions.slice(0, ACP_MAX_SAVED_SESSIONS)));
    } catch {
      // Ignore storage quota or sandbox restrictions.
    }
  }

  private static loadProfile(): StoredProfile {
    try {
      const raw = window.localStorage.getItem(ACP_STORAGE_KEY);
      if (!raw) return EMPTY_PROFILE();
      const parsed = JSON.parse(raw) as Partial<StoredProfile>;
      return {
        command: typeof parsed.command === 'string' ? parsed.command : '',
        args: typeof parsed.args === 'string' ? parsed.args : '',
        label: typeof parsed.label === 'string' ? parsed.label : '',
      };
    } catch {
      return EMPTY_PROFILE();
    }
  }

  private static loadSessions(): SavedWebSession[] {
    try {
      const raw = window.localStorage.getItem(ACP_SESSIONS_STORAGE_KEY);
      if (!raw) return [];
      const parsed = JSON.parse(raw);
      if (!Array.isArray(parsed)) return [];
      return (parsed as SavedWebSession[])
        .filter((s) => s && typeof s.id === 'string' && s.profile && typeof s.profile.command === 'string')
        .sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0));
    } catch {
      return [];
    }
  }
}
