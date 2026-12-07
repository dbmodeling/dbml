/**
 * Node.js VS Code extension host implementation of ACP v1 using `@agentclientprotocol/sdk`.
 */

import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import * as fs from 'node:fs/promises';
import * as path from 'node:path';
import { Readable, Writable } from 'node:stream';
import {
  client,
  ndJsonStream,
  PROTOCOL_VERSION,
  RequestError,
  type ClientConnection,
  type PermissionOption,
  type RequestPermissionResponse,
} from '@agentclientprotocol/sdk';
import {
  ACP_CLIENT_NAME,
  ACP_MAX_FS_BYTES,
  ACP_REGISTRY_FALLBACK_URL,
  ACP_REGISTRY_URL,
} from './constants.js';
import {
  formatSchemaContextPrefix,
  isProtectedSidecarPath,
  type AcpHost,
  type AcpHostCallbacks,
  type AcpSessionBridge,
} from './acpHost.js';

/**
 * Resolves `requestedPath` inside `workspaceRoot`, rejecting `..` traversal,
 * symlink escapes, and `.layout.json` sidecar files.
 */
export async function resolveGuardedWorkspacePath(
  workspaceRoot: string,
  requestedPath: string
): Promise<string> {
  const canonicalRoot = await fs.realpath(workspaceRoot);
  const candidate = path.isAbsolute(requestedPath)
    ? requestedPath
    : path.resolve(canonicalRoot, requestedPath);

  let resolved: string;
  try {
    resolved = await fs.realpath(candidate);
  } catch {
    const parent = path.dirname(candidate);
    const canonicalParent = await fs.realpath(parent);
    resolved = path.resolve(canonicalParent, path.basename(candidate));
  }

  const rel = path.relative(canonicalRoot, resolved);
  if (rel.startsWith('..') || path.isAbsolute(rel)) {
    throw new Error(`Path is outside active workspace: ${requestedPath}`);
  }
  if (isProtectedSidecarPath(resolved)) {
    throw new Error(`Access to layout sidecar is forbidden: ${requestedPath}`);
  }
  return resolved;
}

class NodeAcpSessionBridge implements AcpSessionBridge {
  private child: ChildProcessWithoutNullStreams | null = null;
  private connection: ClientConnection | null = null;
  private sessionId: string | null = null;
  private agentName: string | undefined;
  private permSeq = 0;
  private pendingPermissions = new Map<string, (resp: RequestPermissionResponse) => void>();

  constructor(
    private readonly workspaceRoot: string,
    private readonly callbacks: AcpHostCallbacks
  ) {}

  public async handleCommand(command: Record<string, unknown>): Promise<void> {
    const type = command.type;
    if (type === 'listAgents') {
      const agents = await fetchNodeRegistryAgents();
      if (agents.length > 0) {
        this.callbacks.emitEvent({ type: 'agentsUpdated', agents });
      }
      return;
    }

    if (type === 'installAndConnect') {
      const agent = command.agent as
        | { id?: string; label?: string; command?: string; args?: unknown }
        | undefined;
      const bin = typeof agent?.command === 'string' ? agent.command.trim() : '';
      const args = Array.isArray(agent?.args)
        ? agent.args.filter((a): a is string => typeof a === 'string')
        : [];
      if (!bin) {
        this.callbacks.emitEvent({ type: 'error', message: 'No ACP agent command configured.' });
        return;
      }
      this.callbacks.emitEvent({
        type: 'installProgress',
        agentId: agent?.id ?? bin,
        label: agent?.label ?? bin,
        stage: `Starting ${agent?.label ?? bin}…`,
        downloadedBytes: 0,
      });
      await this.connect(bin, args);
      return;
    }

    if (type === 'connect') {
      const profile = command.profile as { command?: unknown; args?: unknown } | undefined;
      const bin = typeof profile?.command === 'string' ? profile.command.trim() : '';
      const args = Array.isArray(profile?.args)
        ? profile.args.filter((a): a is string => typeof a === 'string')
        : [];
      if (!bin) {
        this.callbacks.emitEvent({ type: 'error', message: 'No ACP agent command configured.' });
        return;
      }
      await this.connect(bin, args);
      return;
    }

    if (type === 'disconnect') {
      this.dispose();
      this.callbacks.emitEvent({ type: 'stateChanged', state: 'disconnected' });
      return;
    }

    if (type === 'resolvePermission') {
      const requestId = typeof command.requestId === 'string' ? command.requestId : '';
      const decision = command.decision as { outcome?: string; optionId?: string } | undefined;
      const resolver = this.pendingPermissions.get(requestId);
      if (resolver) {
        this.pendingPermissions.delete(requestId);
        if (decision?.outcome === 'selected' && typeof decision.optionId === 'string') {
          resolver({ outcome: { outcome: 'selected', optionId: decision.optionId } });
        } else {
          resolver({ outcome: { outcome: 'cancelled' } });
        }
      }
      return;
    }

    if (type === 'cancelTurn') {
      if (this.connection && this.sessionId) {
        await this.connection.agent.notify('session/cancel', { sessionId: this.sessionId });
      }
      return;
    }

    if (type === 'setMode') {
      const modeId = typeof command.modeId === 'string' ? command.modeId : '';
      if (this.connection && this.sessionId && modeId) {
        await this.connection.agent.request('session/set_mode', {
          sessionId: this.sessionId,
          modeId,
        });
        this.callbacks.emitEvent({ type: 'modesUpdated', currentModeId: modeId, modes: [] });
      }
      return;
    }

    if (type === 'setConfigOption') {
      const configId = typeof command.configId === 'string' ? command.configId : '';
      const value = typeof command.value === 'string' ? command.value : '';
      if (this.connection && this.sessionId && configId && value) {
        const resp = await this.connection.agent.request('session/set_config_option', {
          sessionId: this.sessionId,
          configId,
          value,
        });
        this.emitConfigOptions((resp as { configOptions?: unknown }).configOptions);
      }
      return;
    }

    if (type === 'sendPrompt') {
      if (!this.connection || !this.sessionId) {
        this.callbacks.emitEvent({ type: 'error', message: 'ACP session is disconnected.' });
        return;
      }
      const rawText = typeof command.text === 'string' ? command.text : '';
      const prefix = formatSchemaContextPrefix(command.context);
      const fullPrompt = `${prefix}${rawText}`;
      this.callbacks.emitEvent({
        type: 'stateChanged',
        state: 'busy',
        sessionId: this.sessionId,
        agentName: this.agentName,
      });
      try {
        const res = await this.connection.agent.request('session/prompt', {
          sessionId: this.sessionId,
          prompt: [{ type: 'text', text: fullPrompt }],
        });
        this.callbacks.emitEvent({
          type: 'turnCompleted',
          stopReason: String(res.stopReason ?? 'end_turn'),
        });
      } catch (err) {
        this.callbacks.emitEvent({
          type: 'error',
          message: err instanceof Error ? err.message : String(err),
        });
      } finally {
        if (this.connection && this.sessionId) {
          this.callbacks.emitEvent({
            type: 'stateChanged',
            state: 'ready',
            sessionId: this.sessionId,
            agentName: this.agentName,
          });
        }
      }
    }
  }

  private async connect(command: string, args: string[]): Promise<void> {
    this.dispose();
    this.callbacks.emitEvent({ type: 'stateChanged', state: 'connecting' });

    try {
      const child = spawn(command, args, {
        cwd: this.workspaceRoot,
        stdio: ['pipe', 'pipe', 'pipe'],
      });
      this.child = child;

      child.on('error', (err) => {
        this.callbacks.emitEvent({ type: 'error', message: err.message });
        this.dispose();
        this.callbacks.emitEvent({ type: 'stateChanged', state: 'disconnected' });
      });

      const writable = Writable.toWeb(child.stdin) as unknown as WritableStream<Uint8Array>;
      const readable = Readable.toWeb(child.stdout) as unknown as ReadableStream<Uint8Array>;
      const stream = ndJsonStream(writable, readable);

      const app = client()
        .onNotification('session/update', (ctx) => {
          const upd = ctx.params.update as Record<string, unknown>;
          const kind = upd.sessionUpdate;
          if (kind === 'agent_message_chunk') {
            const content = upd.content as { type?: string; text?: string } | undefined;
            if (content?.type === 'text' && typeof content.text === 'string') {
              this.callbacks.emitEvent({ type: 'textDelta', text: content.text });
            }
          } else if (kind === 'agent_thought_chunk') {
            const content = upd.content as { type?: string; text?: string } | undefined;
            if (content?.type === 'text' && typeof content.text === 'string') {
              this.callbacks.emitEvent({ type: 'thoughtDelta', text: content.text });
            }
          } else if (kind === 'tool_call' || kind === 'tool_call_update') {
            this.callbacks.emitEvent({
              type: 'toolCallUpdated',
              toolCallId: String(upd.toolCallId ?? ''),
              title: typeof upd.title === 'string' ? upd.title : '',
              status: typeof upd.status === 'string' ? upd.status : '',
            });
          } else if (kind === 'current_mode_update' && typeof upd.currentModeId === 'string') {
            this.callbacks.emitEvent({
              type: 'modesUpdated',
              currentModeId: upd.currentModeId,
              modes: [],
            });
          } else if (kind === 'config_option_update') {
            this.emitConfigOptions(upd.configOptions);
          }
        })
        .onRequest('session/request_permission', async (ctx) => {
          const req = ctx.params;
          const requestId = `perm-${++this.permSeq}`;
          const title = req.toolCall?.title ?? 'Agent permission request';
          const options = (req.options ?? []).map((opt: PermissionOption) => ({
            optionId: opt.optionId,
            name: opt.name,
            kind: opt.kind,
          }));
          return new Promise<RequestPermissionResponse>((resolve) => {
            this.pendingPermissions.set(requestId, resolve);
            this.callbacks.emitEvent({
              type: 'permissionRequested',
              requestId,
              title,
              options,
            });
          });
        })
        .onRequest('fs/read_text_file', async (ctx) => {
          const req = ctx.params;
          try {
            const canonical = await resolveGuardedWorkspacePath(this.workspaceRoot, req.path);
            const fromDoc = await this.callbacks.readActiveDocument(canonical);
            const raw = fromDoc ?? (await fs.readFile(canonical, 'utf8'));
            if (Buffer.byteLength(raw, 'utf8') > ACP_MAX_FS_BYTES) {
              throw new Error(`File exceeds maximum allowed size (${ACP_MAX_FS_BYTES} bytes)`);
            }
            return { content: raw };
          } catch (err) {
            throw RequestError.invalidParams(err instanceof Error ? err.message : String(err));
          }
        })
        .onRequest('fs/write_text_file', async (ctx) => {
          const req = ctx.params;
          try {
            const canonical = await resolveGuardedWorkspacePath(this.workspaceRoot, req.path);
            if (Buffer.byteLength(req.content, 'utf8') > ACP_MAX_FS_BYTES) {
              throw new Error(`File exceeds maximum allowed size (${ACP_MAX_FS_BYTES} bytes)`);
            }
            const handled = await this.callbacks.writeActiveDocument(canonical, req.content);
            if (!handled) {
              await fs.mkdir(path.dirname(canonical), { recursive: true });
              await fs.writeFile(canonical, req.content, 'utf8');
            }
            return {};
          } catch (err) {
            throw RequestError.invalidParams(err instanceof Error ? err.message : String(err));
          }
        });

      const conn = app.connect(stream);
      this.connection = conn;

      const initRes = await conn.agent.request('initialize', {
        protocolVersion: PROTOCOL_VERSION,
        clientCapabilities: {
          fs: { readTextFile: true, writeTextFile: true },
        },
        clientInfo: { name: ACP_CLIENT_NAME, version: '0.4.3' },
      });
      this.agentName = initRes.agentInfo?.title ?? initRes.agentInfo?.name;

      const sessionRes = await conn.agent.request('session/new', {
        cwd: this.workspaceRoot,
        mcpServers: [],
      });
      this.sessionId = sessionRes.sessionId;

      this.callbacks.emitEvent({
        type: 'stateChanged',
        state: 'ready',
        sessionId: this.sessionId,
        agentName: this.agentName,
      });

      const modesObj = (sessionRes as { modes?: { currentModeId?: string; availableModes?: Array<{ id: string; name: string; description?: string }> } }).modes;
      if (modesObj?.currentModeId) {
        this.callbacks.emitEvent({
          type: 'modesUpdated',
          currentModeId: modesObj.currentModeId,
          modes: (modesObj.availableModes ?? []).map((m) => ({
            id: m.id,
            name: m.name,
            description: m.description,
          })),
        });
      }
      this.emitConfigOptions((sessionRes as { configOptions?: unknown }).configOptions);
    } catch (err) {
      this.callbacks.emitEvent({
        type: 'error',
        message: err instanceof Error ? err.message : String(err),
      });
      this.dispose();
      this.callbacks.emitEvent({ type: 'stateChanged', state: 'disconnected' });
    }
  }

  private emitConfigOptions(raw: unknown): void {
    if (!Array.isArray(raw)) return;
    const options: Array<{
      id: string;
      name: string;
      category?: string;
      currentValue: string;
      choices: Array<{ value: string; name: string }>;
    }> = [];
    for (const item of raw) {
      if (!item || typeof item !== 'object') continue;
      const opt = item as Record<string, unknown>;
      if (typeof opt.id !== 'string' || typeof opt.name !== 'string') continue;
      if (typeof opt.currentValue !== 'string' || !Array.isArray(opt.options)) continue;
      const choices: Array<{ value: string; name: string }> = [];
      for (const entry of opt.options) {
        if (!entry || typeof entry !== 'object') continue;
        const rec = entry as Record<string, unknown>;
        if (typeof rec.value === 'string' && typeof rec.name === 'string') {
          choices.push({ value: rec.value, name: rec.name });
        } else if (Array.isArray(rec.options)) {
          for (const sub of rec.options) {
            if (sub && typeof sub === 'object') {
              const s = sub as Record<string, unknown>;
              if (typeof s.value === 'string' && typeof s.name === 'string') {
                choices.push({ value: s.value, name: s.name });
              }
            }
          }
        }
      }
      options.push({
        id: opt.id,
        name: opt.name,
        category: typeof opt.category === 'string' ? opt.category : undefined,
        currentValue: opt.currentValue,
        choices,
      });
    }
    if (options.length > 0) {
      this.callbacks.emitEvent({ type: 'configOptionsUpdated', options });
    }
  }

  public dispose(): void {
    for (const resolve of this.pendingPermissions.values()) {
      resolve({ outcome: { outcome: 'cancelled' } });
    }
    this.pendingPermissions.clear();
    this.connection?.close();
    this.connection = null;
    this.sessionId = null;
    this.agentName = undefined;
    if (this.child && !this.child.killed) {
      this.child.kill();
    }
    this.child = null;
  }
}

async function fetchNodeRegistryAgents(): Promise<
  Array<{ id: string; label: string; command: string; args: string[]; installed: boolean; source: string }>
> {
  for (const url of [ACP_REGISTRY_URL, ACP_REGISTRY_FALLBACK_URL]) {
    try {
      const res = await fetch(url);
      if (!res.ok) continue;
      const body = (await res.json()) as {
        agents?: Array<{
          id?: string;
          name?: string;
          distribution?: {
            npx?: { package?: string; args?: string[] };
            uvx?: { package?: string; args?: string[] };
          };
        }>;
      };
      const out: Array<{
        id: string;
        label: string;
        command: string;
        args: string[];
        installed: boolean;
        source: string;
      }> = [];
      for (const a of body.agents ?? []) {
        if (!a.id || !a.name) continue;
        if (a.distribution?.npx?.package) {
          out.push({
            id: a.id,
            label: a.name,
            command: 'npx',
            args: ['-y', a.distribution.npx.package, ...(a.distribution.npx.args ?? [])],
            installed: true,
            source: 'registry',
          });
        } else if (a.distribution?.uvx?.package) {
          out.push({
            id: a.id,
            label: a.name,
            command: 'uvx',
            args: [a.distribution.uvx.package, ...(a.distribution.uvx.args ?? [])],
            installed: true,
            source: 'registry',
          });
        }
      }
      if (out.length > 0) return out;
    } catch {
      // Try fallback URL or offline built-in catalog.
    }
  }
  return [];
}

export const nodeAcpHost: AcpHost = {
  createSession(workspaceRoot, callbacks) {
    return new NodeAcpSessionBridge(workspaceRoot, callbacks);
  },
};
