/**
 * Mock mínimo da API `vscode` para testes headless (vitest).
 * Cobre só o que `customEditor.ts` / `extension.ts` usam; o estado fica em `mockState`
 * e é zerado com `resetMock()` entre os testes.
 */

type Listener<T> = (e: T) => unknown;

export class Uri {
  private constructor(
    readonly scheme: string,
    readonly authority: string,
    readonly path: string,
    readonly query: string = '',
    readonly fragment: string = ''
  ) {}

  static file(path: string): Uri {
    return new Uri('file', '', path.replace(/\\/g, '/'));
  }

  static parse(value: string): Uri {
    const m = /^([a-zA-Z][\w+.-]*):(?:\/\/([^/?#]*))?([^?#]*)(?:\?([^#]*))?(?:#(.*))?$/.exec(value);
    if (!m) throw new Error(`Invalid URI: ${value}`);
    return new Uri(m[1], m[2] ?? '', decodeURIComponent(m[3]), m[4] ?? '', m[5] ?? '');
  }

  static joinPath(base: Uri, ...parts: string[]): Uri {
    const segments = base.path.split('/');
    for (const part of parts) {
      for (const seg of part.split('/')) {
        if (seg === '..') segments.pop();
        else if (seg !== '.' && seg !== '') segments.push(seg);
      }
    }
    return base.with({ path: segments.join('/') || '/' });
  }

  get fsPath(): string {
    return this.path;
  }

  with(change: { scheme?: string; authority?: string; path?: string; query?: string; fragment?: string }): Uri {
    return new Uri(
      change.scheme ?? this.scheme,
      change.authority ?? this.authority,
      change.path ?? this.path,
      change.query ?? this.query,
      change.fragment ?? this.fragment
    );
  }

  toString(): string {
    return `${this.scheme}://${this.authority}${this.path}${this.query ? `?${this.query}` : ''}`;
  }
}

export class Position {
  constructor(readonly line: number, readonly character: number) {}
}

export class Range {
  readonly start: Position;
  readonly end: Position;
  constructor(a: Position | number, b: Position | number, c?: number, d?: number) {
    if (typeof a === 'number') {
      this.start = new Position(a, b as number);
      this.end = new Position(c as number, d as number);
    } else {
      this.start = a;
      this.end = b as Position;
    }
  }
}

export class WorkspaceEdit {
  readonly replacements: Array<{ uri: Uri; range: Range; text: string }> = [];
  readonly insertions: Array<{ uri: Uri; position: Position; text: string }> = [];
  replace(uri: Uri, range: Range, text: string): void {
    this.replacements.push({ uri, range, text });
  }
  insert(uri: Uri, position: Position, text: string): void {
    this.insertions.push({ uri, position, text });
  }
}

export enum ProgressLocation {
  SourceControl = 1,
  Window = 10,
  Notification = 15,
}

export enum DiagnosticSeverity {
  Error = 0,
  Warning = 1,
  Information = 2,
  Hint = 3,
}

export class Diagnostic {
  constructor(readonly range: Range, readonly message: string, readonly severity: DiagnosticSeverity = DiagnosticSeverity.Error) {}
}

export enum ViewColumn {
  Active = -1,
  Beside = -2,
  One = 1,
}

export enum StatusBarAlignment {
  Left = 1,
  Right = 2,
}

export enum ConfigurationTarget {
  Global = 1,
  Workspace = 2,
  WorkspaceFolder = 3,
}

export interface MockState {
  files: Map<string, Uint8Array>;
  workspaceFolders: Array<{ uri: Uri; name: string; index: number }> | undefined;
  isTrusted: boolean;
  config: Record<string, { globalValue?: unknown; workspaceValue?: unknown; workspaceFolderValue?: unknown; defaultValue?: unknown }>;
  configUpdates: Array<{ key: string; value: unknown; target: unknown }>;
  findFilesCalls: Array<{ include: unknown; exclude: unknown; max: unknown }>;
  executed: Array<{ command: string; args: unknown[] }>;
  /** Gancho chamado por `executeCommand` (ex.: simular a aba que o comando abriria). */
  onExecute: ((command: string, args: unknown[]) => void) | null;
  applyEditResult: boolean;
  /** Chamado quando `applyEdit` tem sucesso (o harness usa para subir `document.version`). */
  afterApplyEdit: ((edit: WorkspaceEdit) => void) | null;
  textListeners: Array<Listener<{ document: { uri: Uri } }>>;
  messages: { warnings: Array<{ message: string; items: string[] }>; infos: string[]; errors: string[] };
  /** Respostas (em ordem) para `showWarningMessage` com botões; padrão: `undefined` (descartado). */
  warningAnswers: Array<string | undefined>;
  /** Respostas (em ordem) para `showInformationMessage` com botões; os botões de cada chamada ficam em `infoItems`. */
  infoAnswers: Array<string | undefined>;
  infoItems: string[][];
  saveDialogResult: Uri | undefined;
  writeError: Error | undefined;
  registeredEditors: Array<{ viewType: string; provider: unknown; options: any }>;
  registeredWebviewViews: Array<{ viewId: string; provider: unknown }>;
  outputChannels: Array<{ name: string; lines: string[]; shown?: number }>;
  closeListeners: Array<Listener<{ uri: Uri }>>;
  diagnosticListeners: Array<Listener<{ uris: Uri[] }>>;
  statusItems: MockStatusBarItem[];
  commandHandlers: Map<string, (...args: any[]) => unknown>;
  /** Escolhe o item devolvido por `showQuickPick` (padrão: descartado). */
  quickPickChoose: ((items: any[]) => unknown) | null;
  quickPickCalls: Array<{ items: any[]; options: unknown }>;
  treeViews: MockTreeView[];
  /** Resultado de `showOpenDialog` (padrão: descartado) e as opções de cada chamada. */
  openDialogResult: Uri[] | undefined;
  openDialogCalls: unknown[];
  saveDialogCalls: unknown[];
  /** Respostas (em ordem) de `showInputBox`; `undefined` cancela. As opções de cada chamada ficam em `inputBoxCalls`. */
  inputBoxAnswers: Array<string | undefined>;
  inputBoxCalls: any[];
  /** Respostas (em ordem) de `showErrorMessage` com botões. */
  errorAnswers: Array<string | undefined>;
  errorItems: string[][];
  /** URLs abertas por `env.openExternal`. */
  externalUrls: string[];
  clipboardText: string;
  /** Documentos criados por `openTextDocument({ language, content })` e os mostrados com `showTextDocument`. */
  openedDocuments: Array<{ uri: Uri; language?: string; content: string }>;
  shownDocuments: Uri[];
  /** Documentos abertos que `openTextDocument(uri)` devolve, por URI. */
  textDocuments: Map<string, { uri: Uri; getText(): string; lineCount: number; lineAt(n: number): { range: { end: Position } }; positionAt?(offset: number): Position }>;
  progressCalls: Array<{ title?: string; location: unknown }>;
  /** Assinantes de mudanças de abas (`onDidChangeTabs` / `onDidChangeTabGroups`). */
  tabListeners: Array<() => void>;
  /** Editor de texto ativo (`window.activeTextEditor`) e os ouvintes de `onDidChangeActiveTextEditor`. */
  activeTextEditor: MockTextEditor | undefined;
  activeEditorListeners: Array<Listener<MockTextEditor | undefined>>;
  /** Grupos de abas (`window.tabGroups`): cada aba tem `input` (`TabInputText`, `TabInputCustom`, ...). */
  tabGroups: MockTabGroup[];
  /** Chamadas a `showTextDocument(doc, options)`. */
  textDocumentShows: Array<{ uri: Uri; options: unknown }>;
  /** Assinantes de foco da janela (`window.onDidChangeWindowState`). */
  windowStateListeners: Array<Listener<{ focused: boolean }>>;
  /** Assinantes de `workspace.onDidGrantWorkspaceTrust`. */
  trustListeners: Array<() => void>;
}

export interface MockTextEditor {
  document: { uri: Uri };
  viewColumn?: number;
}
export interface MockTab {
  input: unknown;
  /** Aba em modo preview (itálico); padrão `false`. */
  isPreview?: boolean;
}
export interface MockTabGroup {
  tabs: MockTab[];
  activeTab: MockTab | undefined;
}

export interface MockStatusBarItem {
  alignment: StatusBarAlignment;
  priority: number | undefined;
  text: string;
  tooltip: string | undefined;
  command: string | undefined;
  visible: boolean;
  show(): void;
  hide(): void;
  dispose(): void;
}

function fresh(): MockState {
  return {
    files: new Map(),
    workspaceFolders: undefined,
    isTrusted: true,
    config: {},
    configUpdates: [],
    findFilesCalls: [],
    executed: [],
    onExecute: null,
    applyEditResult: true,
    afterApplyEdit: null,
    textListeners: [],
    messages: { warnings: [], infos: [], errors: [] },
    warningAnswers: [],
    infoAnswers: [],
    infoItems: [],
    saveDialogResult: undefined,
    writeError: undefined,
    registeredEditors: [],
    registeredWebviewViews: [],
    outputChannels: [],
    closeListeners: [],
    diagnosticListeners: [],
    statusItems: [],
    commandHandlers: new Map(),
    quickPickChoose: null,
    quickPickCalls: [],
    treeViews: [],
    openDialogResult: undefined,
    openDialogCalls: [],
    saveDialogCalls: [],
    inputBoxAnswers: [],
    inputBoxCalls: [],
    errorAnswers: [],
    errorItems: [],
    externalUrls: [],
    clipboardText: '',
    openedDocuments: [],
    shownDocuments: [],
    textDocuments: new Map(),
    progressCalls: [],
    tabListeners: [],
    activeTextEditor: undefined,
    activeEditorListeners: [],
    tabGroups: [],
    textDocumentShows: [],
    windowStateListeners: [],
    trustListeners: [],
  };
}

export const mockState: MockState = fresh();

export function resetMock(): void {
  Object.assign(mockState, fresh());
}

function emitter<T>() {
  const listeners: Array<Listener<T>> = [];
  const event = (l: Listener<T>) => {
    listeners.push(l);
    return { dispose: () => removeItem(listeners, l) };
  };
  return { event, fire: (e: T) => listeners.forEach((l) => l(e)), listeners };
}

export class EventEmitter<T> {
  private readonly inner = emitter<T>();
  readonly event = this.inner.event;
  fire(e: T): void {
    this.inner.fire(e);
  }
}

const noopEvent = () => () => ({ dispose() {} });

export const workspace = {
  get workspaceFolders() {
    return mockState.workspaceFolders;
  },
  get isTrusted() {
    return mockState.isTrusted;
  },
  /** Documentos abertos (`openTextDocument` por URI devolve os mesmos). */
  get textDocuments() {
    return [...mockState.textDocuments.values()];
  },
  getWorkspaceFolder(uri: Uri) {
    return mockState.workspaceFolders?.find((folder) => uri.path === folder.uri.path || uri.path.startsWith(`${folder.uri.path}/`));
  },
  asRelativePath(uri: Uri | string): string {
    const path = typeof uri === 'string' ? uri : uri.path;
    return path.replace(/^.*\//, '');
  },
  async openTextDocument(arg: Uri | { language?: string; content?: string }) {
    if (arg instanceof Uri) {
      const doc = mockState.textDocuments.get(arg.toString());
      if (!doc) throw new Error(`ENOENT: ${arg.toString()}`);
      return doc;
    }
    const uri = Uri.parse(`untitled:Untitled-${mockState.openedDocuments.length + 1}`);
    const content = arg.content ?? '';
    mockState.openedDocuments.push({ uri, language: arg.language, content });
    return { uri, getText: () => content, lineCount: 1, lineAt: () => ({ range: { end: new Position(0, content.length) } }) };
  },
  async findFiles(include: unknown, exclude?: unknown, max?: unknown): Promise<Uri[]> {
    mockState.findFilesCalls.push({ include, exclude, max });
    return [...mockState.files.keys()].filter((k) => k.endsWith('.dbml')).map((k) => Uri.parse(k));
  },
  getConfiguration(section?: string) {
    const full = (key: string) => (section ? `${section}.${key}` : key);
    return {
      get: <T>(key: string, fallback?: T): T | undefined => {
        const c = mockState.config[full(key)];
        return (c?.workspaceFolderValue ?? c?.workspaceValue ?? c?.globalValue ?? c?.defaultValue ?? fallback) as T | undefined;
      },
      inspect: (key: string) => mockState.config[full(key)],
      update: async (key: string, value: unknown, target?: unknown) => {
        mockState.configUpdates.push({ key: full(key), value, target });
        const entry = (mockState.config[full(key)] ??= {});
        if (target === ConfigurationTarget.Global) entry.globalValue = value;
      },
    };
  },
  fs: {
    async readFile(uri: Uri): Promise<Uint8Array> {
      const data = mockState.files.get(uri.toString());
      if (!data) throw new Error(`ENOENT: ${uri.toString()}`);
      return data;
    },
    async writeFile(uri: Uri, content: Uint8Array): Promise<void> {
      if (mockState.writeError) throw mockState.writeError;
      mockState.files.set(uri.toString(), content);
    },
    async rename(from: Uri, to: Uri): Promise<void> {
      const data = mockState.files.get(from.toString());
      if (!data) throw new Error('ENOENT');
      mockState.files.delete(from.toString());
      mockState.files.set(to.toString(), data);
    },
    async delete(uri: Uri): Promise<void> {
      mockState.files.delete(uri.toString());
    },
    async stat(uri: Uri): Promise<{ type: number }> {
      if (!mockState.files.has(uri.toString())) throw new Error('ENOENT');
      return { type: 1 };
    },
  },
  async applyEdit(edit: WorkspaceEdit): Promise<boolean> {
    if (mockState.applyEditResult) mockState.afterApplyEdit?.(edit);
    return mockState.applyEditResult;
  },
  onDidChangeTextDocument(l: Listener<{ document: { uri: Uri } }>) {
    mockState.textListeners.push(l);
    return { dispose: () => removeItem(mockState.textListeners, l) };
  },
  onDidSaveTextDocument: noopEvent(),
  onDidCloseTextDocument(l: Listener<{ uri: Uri }>) {
    mockState.closeListeners.push(l);
    return { dispose: () => removeItem(mockState.closeListeners, l) };
  },
  onDidCreateFiles: noopEvent(),
  onDidDeleteFiles: noopEvent(),
  onDidRenameFiles: noopEvent(),
  onDidChangeConfiguration: noopEvent(),
  onDidGrantWorkspaceTrust(l: () => void) {
    mockState.trustListeners.push(l);
    return { dispose: () => removeItem(mockState.trustListeners, l) };
  },
  createFileSystemWatcher: () => ({ onDidCreate() {}, onDidDelete() {}, onDidChange() {}, dispose() {} }),
};

export const languages = {
  createDiagnosticCollection(name?: string) {
    const entries = new Map<string, unknown[]>();
    const notify = (uri: Uri) => mockState.diagnosticListeners.forEach((l) => l({ uris: [uri] }));
    return {
      name,
      set(uri: Uri, list: unknown[]) {
        entries.set(uri.toString(), [...list]);
        notify(uri);
      },
      get: (uri: Uri) => entries.get(uri.toString()),
      has: (uri: Uri) => entries.has(uri.toString()),
      delete(uri: Uri) {
        if (entries.delete(uri.toString())) notify(uri);
      },
      clear: () => entries.clear(),
      dispose() {},
    };
  },
  onDidChangeDiagnostics(l: Listener<{ uris: Uri[] }>) {
    mockState.diagnosticListeners.push(l);
    return { dispose: () => removeItem(mockState.diagnosticListeners, l) };
  },
};

/** Remove `item` da lista se estiver nela (dispose repetido não pode apagar outro item com `splice(-1, 1)`). */
function removeItem<T>(list: T[], item: T): void {
  const index = list.indexOf(item);
  if (index >= 0) list.splice(index, 1);
}

export class TabInputText {
  constructor(readonly uri: Uri) {}
}
export class TabInputCustom {
  constructor(readonly uri: Uri, readonly viewType: string) {}
}
export class TabInputTextDiff {
  constructor(readonly original: Uri, readonly modified: Uri) {}
}

/** Simula o usuário ativando outra aba no grupo ativo: atualiza `tabGroups` e notifica os assinantes. */
export function setActiveTab(input: unknown): void {
  const tab = input === undefined ? undefined : { input };
  if (mockState.tabGroups.length === 0) mockState.tabGroups.push({ tabs: [], activeTab: undefined });
  mockState.tabGroups[0].activeTab = tab;
  [...mockState.tabListeners].forEach((l) => l());
}

const tabEvent = (l: () => void) => {
  mockState.tabListeners.push(l);
  return { dispose: () => void removeItem(mockState.tabListeners, l) };
};

export function fireWindowFocus(focused: boolean): void {
  [...mockState.windowStateListeners].forEach((l) => l({ focused }));
}

export const window = {
  onDidChangeWindowState(l: Listener<{ focused: boolean }>) {
    mockState.windowStateListeners.push(l);
    return { dispose: () => removeItem(mockState.windowStateListeners, l) };
  },
  get activeTextEditor() {
    return mockState.activeTextEditor;
  },
  onDidChangeActiveTextEditor(l: Listener<MockTextEditor | undefined>) {
    mockState.activeEditorListeners.push(l);
    return { dispose: () => removeItem(mockState.activeEditorListeners, l) };
  },
  tabGroups: {
    get all() {
      return mockState.tabGroups;
    },
    get activeTabGroup() {
      return mockState.tabGroups[0] ?? { tabs: [], activeTab: undefined };
    },
    onDidChangeTabs: tabEvent,
    onDidChangeTabGroups: tabEvent,
  },
  createStatusBarItem(alignment: StatusBarAlignment, priority?: number): MockStatusBarItem {
    const item: MockStatusBarItem = {
      alignment,
      priority,
      text: '',
      tooltip: undefined,
      command: undefined,
      visible: false,
      show: () => void (item.visible = true),
      hide: () => void (item.visible = false),
      dispose: () => void (item.visible = false),
    };
    mockState.statusItems.push(item);
    return item;
  },
  async showQuickPick(items: any[], options?: unknown): Promise<unknown> {
    mockState.quickPickCalls.push({ items, options });
    return mockState.quickPickChoose?.(items);
  },
  createTreeView(id: string, options: any) {
    const view = new MockTreeView(id, options);
    mockState.treeViews.push(view);
    return view;
  },
  createOutputChannel(name: string) {
    const lines: string[] = [];
    const channel = { name, lines, shown: 0 };
    mockState.outputChannels.push(channel);
    return { appendLine: (line: string) => void lines.push(line), show: () => void channel.shown++, dispose() {} };
  },
  registerCustomEditorProvider(viewType: string, provider: unknown, options: unknown) {
    mockState.registeredEditors.push({ viewType, provider, options });
    return { dispose() {} };
  },
  registerWebviewViewProvider(viewId: string, provider: unknown) {
    mockState.registeredWebviewViews.push({ viewId, provider });
    return { dispose() {} };
  },
  async showSaveDialog(options?: unknown): Promise<Uri | undefined> {
    mockState.saveDialogCalls.push(options);
    return mockState.saveDialogResult;
  },
  async showOpenDialog(options?: unknown): Promise<Uri[] | undefined> {
    mockState.openDialogCalls.push(options);
    return mockState.openDialogResult;
  },
  async showInputBox(options?: unknown): Promise<string | undefined> {
    mockState.inputBoxCalls.push(options);
    return mockState.inputBoxAnswers.shift();
  },
  async withProgress<T>(options: { title?: string; location: unknown }, task: () => Promise<T>): Promise<T> {
    mockState.progressCalls.push(options);
    return task();
  },
  async showTextDocument(doc: { uri: Uri }, options?: unknown): Promise<void> {
    mockState.shownDocuments.push(doc.uri);
    mockState.textDocumentShows.push({ uri: doc.uri, options });
  },
  async showInformationMessage(message: string, ...rest: unknown[]): Promise<string | undefined> {
    mockState.messages.infos.push(message);
    mockState.infoItems.push(rest.filter((r): r is string => typeof r === 'string'));
    return mockState.infoAnswers.shift();
  },
  async showWarningMessage(message: string, ...rest: unknown[]): Promise<string | undefined> {
    const items = rest.filter((r): r is string => typeof r === 'string');
    mockState.messages.warnings.push({ message, items });
    return mockState.warningAnswers.shift();
  },
  async showErrorMessage(message: string, ...rest: unknown[]): Promise<string | undefined> {
    mockState.messages.errors.push(message);
    mockState.errorItems.push(rest.filter((r): r is string => typeof r === 'string'));
    return mockState.errorAnswers.shift();
  },
};

/** Idioma do VS Code simulado (`vscode.env.language`). */
export const version = '1.95.0';

export const env = {
  language: 'en',
  async openExternal(target: Uri): Promise<boolean> {
    mockState.externalUrls.push(target.toString());
    return true;
  },
  clipboard: {
    async readText(): Promise<string> {
      return mockState.clipboardText;
    },
    async writeText(text: string): Promise<void> {
      mockState.clipboardText = text;
    },
  },
};

export const commands = {
  registerCommand(command: string, handler: (...args: any[]) => unknown) {
    mockState.commandHandlers.set(command, handler);
    return { dispose: () => void mockState.commandHandlers.delete(command) };
  },
  async executeCommand(command: string, ...args: unknown[]): Promise<undefined> {
    mockState.executed.push({ command, args });
    mockState.onExecute?.(command, args);
    return undefined;
  },
};

// --- Tree views ------------------------------------------------------------------------------

export class ThemeIcon {
  constructor(readonly id: string) {}
}

export enum TreeItemCollapsibleState {
  None = 0,
  Collapsed = 1,
  Expanded = 2,
}

export class TreeItem {
  id?: string;
  description?: string | boolean;
  iconPath?: unknown;
  tooltip?: unknown;
  contextValue?: string;
  command?: unknown;
  resourceUri?: Uri;
  constructor(readonly label: string, readonly collapsibleState: TreeItemCollapsibleState = TreeItemCollapsibleState.None) {}
}

export class DataTransferItem {
  constructor(readonly value: unknown) {}
  async asString(): Promise<string> {
    return typeof this.value === 'string' ? this.value : String(this.value ?? '');
  }
}

export class DataTransfer {
  private readonly items = new Map<string, DataTransferItem>();
  get(mimeType: string): DataTransferItem | undefined {
    return this.items.get(mimeType);
  }
  set(mimeType: string, value: DataTransferItem): void {
    this.items.set(mimeType, value);
  }
}

/** `TreeView` falso: guarda os `reveal` pedidos e deixa o teste disparar a seleção do usuário. */
export class MockTreeView {
  visible = true;
  /** Texto de apoio ao lado do título da view (`TreeView.description`). */
  description: string | undefined;
  readonly revealed: Array<{ element: unknown; options: unknown }> = [];
  private readonly selectionListeners: Array<Listener<{ selection: readonly unknown[] }>> = [];
  private readonly expandListeners: Array<Listener<{ element: unknown }>> = [];
  private readonly collapseListeners: Array<Listener<{ element: unknown }>> = [];
  constructor(readonly id: string, readonly options: any) {}
  readonly onDidChangeSelection = (l: Listener<{ selection: readonly unknown[] }>) => {
    this.selectionListeners.push(l);
    return { dispose: () => removeItem(this.selectionListeners, l) };
  };
  readonly onDidExpandElement = (l: Listener<{ element: unknown }>) => {
    this.expandListeners.push(l);
    return { dispose: () => removeItem(this.expandListeners, l) };
  };
  readonly onDidCollapseElement = (l: Listener<{ element: unknown }>) => {
    this.collapseListeners.push(l);
    return { dispose: () => removeItem(this.collapseListeners, l) };
  };
  async reveal(element: unknown, options?: unknown): Promise<void> {
    this.revealed.push({ element, options });
  }
  /** Simula o usuário selecionando itens na árvore. */
  select(...elements: unknown[]): void {
    this.selectionListeners.forEach((l) => l({ selection: elements }));
  }
  expand(element: unknown): void {
    this.expandListeners.forEach((l) => l({ element }));
  }
  collapse(element: unknown): void {
    this.collapseListeners.forEach((l) => l({ element }));
  }
  dispose(): void {}
}
