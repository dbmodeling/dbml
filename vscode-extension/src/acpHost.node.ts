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
  ACP_CLIENT_VERSION,
  ACP_DEFAULT_STOP_REASON,
  ACP_HOST_ERROR,
  ACP_MAX_FS_BYTES,
  ACP_PERMISSION_ID_PREFIX,
  ACP_COMPANION_CLIS,
  ACP_NATIVE_AGENTS,
  ACP_PATH_SOURCE,
  ACP_REGISTRY_SOURCE,
  ACP_WINDOWS_EXECUTABLE_EXTS,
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
    switch (command.type) {
      case 'listAgents':
        return this.listAgents();
      case 'installAndConnect':
        return this.installAndConnect(command.agent);
      case 'connect':
        return this.connectProfile(command.profile);
      case 'disconnect':
        this.dispose();
        this.callbacks.emitEvent({ type: 'stateChanged', state: 'disconnected' });
        return;
      case 'resolvePermission':
        return this.resolvePermission(command.requestId, command.decision);
      case 'cancelTurn':
        return this.cancelTurn();
      case 'setMode':
        return this.setMode(command.modeId);
      case 'setConfigOption':
        return this.setConfigOption(command.configId, command.value);
      case 'sendPrompt':
        return this.sendPrompt(command.text, command.context);
    }
  }

  /** `command` + `args` de um perfil/agente vindo da Webview (campos não confiáveis). */
  private static commandLine(spec: { command?: unknown; args?: unknown } | undefined): { bin: string; args: string[] } {
    const bin = typeof spec?.command === 'string' ? spec.command.trim() : '';
    const args = Array.isArray(spec?.args) ? spec.args.filter((a): a is string => typeof a === 'string') : [];
    return { bin, args };
  }

  private async listAgents(): Promise<void> {
    const native = await findNativeAgents();
    const known = new Set(native.flatMap((a) => [a.id, a.label.toLowerCase()]));
    const registry = (await fetchNodeRegistryAgents()).filter(
      (a) => !known.has(a.id) && !known.has(a.label.toLowerCase())
    );
    const agents = [...native, ...registry].sort((a, b) => Number(b.installed) - Number(a.installed));
    // Emite mesmo vazio: a Webview espera a resposta para encerrar o "Refreshing…".
    this.callbacks.emitEvent({ type: 'agentsUpdated', agents });
  }

  private async installAndConnect(rawAgent: unknown): Promise<void> {
    const agent = rawAgent as { id?: string; label?: string; command?: string; args?: unknown } | undefined;
    const { bin, args } = NodeAcpSessionBridge.commandLine(agent);
    if (!bin) {
      this.callbacks.emitEvent({ type: 'error', message: ACP_HOST_ERROR.NO_COMMAND });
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
  }

  private async connectProfile(rawProfile: unknown): Promise<void> {
    const { bin, args } = NodeAcpSessionBridge.commandLine(rawProfile as { command?: unknown; args?: unknown } | undefined);
    if (!bin) {
      this.callbacks.emitEvent({ type: 'error', message: ACP_HOST_ERROR.NO_COMMAND });
      return;
    }
    await this.connect(bin, args);
  }

  private resolvePermission(rawRequestId: unknown, rawDecision: unknown): void {
    const requestId = typeof rawRequestId === 'string' ? rawRequestId : '';
    const decision = rawDecision as { outcome?: string; optionId?: string } | undefined;
    const resolver = this.pendingPermissions.get(requestId);
    if (!resolver) return;
    this.pendingPermissions.delete(requestId);
    if (decision?.outcome === 'selected' && typeof decision.optionId === 'string') {
      resolver({ outcome: { outcome: 'selected', optionId: decision.optionId } });
    } else {
      resolver({ outcome: { outcome: 'cancelled' } });
    }
  }

  private async cancelTurn(): Promise<void> {
    if (this.connection && this.sessionId) {
      await this.connection.agent.notify('session/cancel', { sessionId: this.sessionId });
    }
  }

  private async setMode(rawModeId: unknown): Promise<void> {
    const modeId = typeof rawModeId === 'string' ? rawModeId : '';
    if (this.connection && this.sessionId && modeId) {
      await this.connection.agent.request('session/set_mode', {
        sessionId: this.sessionId,
        modeId,
      });
      this.callbacks.emitEvent({ type: 'modesUpdated', currentModeId: modeId, modes: [] });
    }
  }

  private async setConfigOption(rawConfigId: unknown, rawValue: unknown): Promise<void> {
    const configId = typeof rawConfigId === 'string' ? rawConfigId : '';
    const value = typeof rawValue === 'string' ? rawValue : '';
    if (this.connection && this.sessionId && configId && value) {
      const resp = await this.connection.agent.request('session/set_config_option', {
        sessionId: this.sessionId,
        configId,
        value,
      });
      this.emitConfigOptions((resp as { configOptions?: unknown }).configOptions);
    }
  }

  private emitReady(): void {
    this.callbacks.emitEvent({
      type: 'stateChanged',
      state: 'ready',
      sessionId: this.sessionId!,
      agentName: this.agentName,
    });
  }

  private emitError(err: unknown): void {
    this.callbacks.emitEvent({
      type: 'error',
      message: err instanceof Error ? err.message : String(err),
    });
  }

  private async sendPrompt(rawText: unknown, context: unknown): Promise<void> {
    if (!this.connection || !this.sessionId) {
      this.callbacks.emitEvent({ type: 'error', message: ACP_HOST_ERROR.DISCONNECTED });
      return;
    }
    const text = typeof rawText === 'string' ? rawText : '';
    const fullPrompt = `${formatSchemaContextPrefix(context)}${text}`;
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
        stopReason: String(res.stopReason ?? ACP_DEFAULT_STOP_REASON),
      });
    } catch (err) {
      this.emitError(err);
    } finally {
      if (this.connection && this.sessionId) this.emitReady();
    }
  }

  private async connect(command: string, args: string[]): Promise<void> {
    this.dispose();
    this.callbacks.emitEvent({ type: 'stateChanged', state: 'connecting' });

    try {
      const child = this.spawnAgent(command, args);
      const writable = Writable.toWeb(child.stdin) as unknown as WritableStream<Uint8Array>;
      const readable = Readable.toWeb(child.stdout) as unknown as ReadableStream<Uint8Array>;
      const stream = ndJsonStream(writable, readable);
      const conn = this.buildClient().connect(stream);
      this.connection = conn;
      await this.openSession(conn);
    } catch (err) {
      this.emitError(err);
      this.dispose();
      this.callbacks.emitEvent({ type: 'stateChanged', state: 'disconnected' });
    }
  }

  private spawnAgent(command: string, args: string[]): ChildProcessWithoutNullStreams {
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
    return child;
  }

  /** Cliente ACP com os handlers de notificações (`session/update`) e pedidos do agente. */
  private buildClient() {
    return client()
      .onNotification('session/update', (ctx) => this.onSessionUpdate(ctx.params.update as Record<string, unknown>))
      .onRequest('session/request_permission', async (ctx) => this.requestPermission(ctx.params))
      .onRequest('fs/read_text_file', async (ctx) => this.readTextFile(ctx.params.path))
      .onRequest('fs/write_text_file', async (ctx) => this.writeTextFile(ctx.params.path, ctx.params.content));
  }

  private onSessionUpdate(upd: Record<string, unknown>): void {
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
  }

  private requestPermission(req: {
    toolCall?: { title?: string | null } | null;
    options?: PermissionOption[] | null;
  }): Promise<RequestPermissionResponse> {
    const requestId = `${ACP_PERMISSION_ID_PREFIX}${++this.permSeq}`;
    const title = req.toolCall?.title ?? ACP_HOST_ERROR.DEFAULT_PERMISSION_TITLE;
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
  }

  private async readTextFile(requestedPath: string): Promise<{ content: string }> {
    try {
      const canonical = await resolveGuardedWorkspacePath(this.workspaceRoot, requestedPath);
      const fromDoc = await this.callbacks.readActiveDocument(canonical);
      const raw = fromDoc ?? (await fs.readFile(canonical, 'utf8'));
      if (Buffer.byteLength(raw, 'utf8') > ACP_MAX_FS_BYTES) {
        throw new Error(ACP_HOST_ERROR.fileTooLarge(ACP_MAX_FS_BYTES));
      }
      return { content: raw };
    } catch (err) {
      throw RequestError.invalidParams(err instanceof Error ? err.message : String(err));
    }
  }

  private async writeTextFile(requestedPath: string, content: string): Promise<Record<string, never>> {
    try {
      const canonical = await resolveGuardedWorkspacePath(this.workspaceRoot, requestedPath);
      if (Buffer.byteLength(content, 'utf8') > ACP_MAX_FS_BYTES) {
        throw new Error(ACP_HOST_ERROR.fileTooLarge(ACP_MAX_FS_BYTES));
      }
      const handled = await this.callbacks.writeActiveDocument(canonical, content);
      if (!handled) {
        await fs.mkdir(path.dirname(canonical), { recursive: true });
        await fs.writeFile(canonical, content, 'utf8');
      }
      return {};
    } catch (err) {
      throw RequestError.invalidParams(err instanceof Error ? err.message : String(err));
    }
  }

  /** `initialize` + `session/new`; anuncia `ready` e depois modos e config options da sessão. */
  private async openSession(conn: ClientConnection): Promise<void> {
    const initRes = await conn.agent.request('initialize', {
      protocolVersion: PROTOCOL_VERSION,
      clientCapabilities: {
        fs: { readTextFile: true, writeTextFile: true },
      },
      clientInfo: { name: ACP_CLIENT_NAME, version: ACP_CLIENT_VERSION },
    });
    this.agentName = initRes.agentInfo?.title ?? initRes.agentInfo?.name;

    const sessionRes = await conn.agent.request('session/new', {
      cwd: this.workspaceRoot,
      mcpServers: [],
    });
    this.sessionId = sessionRes.sessionId;
    this.emitReady();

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

/** Procura `command` nos diretórios de `pathVar`. */
export async function isOnPath(command: string, pathVar = process.env.PATH ?? ''): Promise<boolean> {
  const exts = process.platform === 'win32' ? ACP_WINDOWS_EXECUTABLE_EXTS : [''];
  for (const dir of pathVar.split(path.delimiter).filter(Boolean)) {
    for (const ext of exts) {
      const stat = await fs.stat(path.join(dir, `${command}${ext}`)).catch(() => null);
      if (stat?.isFile()) return true;
    }
  }
  return false;
}

async function isAdapterInstalled(agentId: string): Promise<boolean> {
  const cli = Object.hasOwn(ACP_COMPANION_CLIS, agentId) ? ACP_COMPANION_CLIS[agentId] : undefined;
  return cli ? isOnPath(cli) : false;
}

async function findNativeAgents() {
  const found = await Promise.all(
    ACP_NATIVE_AGENTS.map(async (a) => ((await isOnPath(a.command)) ? a : null))
  );
  return found
    .filter((a) => a !== null)
    .map((a) => ({ ...a, args: [...a.args], installed: true, source: ACP_PATH_SOURCE }));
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
            installed: await isAdapterInstalled(a.id),
            source: ACP_REGISTRY_SOURCE,
          });
        } else if (a.distribution?.uvx?.package) {
          out.push({
            id: a.id,
            label: a.name,
            command: 'uvx',
            args: [a.distribution.uvx.package, ...(a.distribution.uvx.args ?? [])],
            installed: await isAdapterInstalled(a.id),
            source: ACP_REGISTRY_SOURCE,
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
