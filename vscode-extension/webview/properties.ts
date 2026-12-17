import {
  DIAGRAM_COMMAND,
  DIAGRAM_EVENT,
  DIAGRAM_ROOT_ID,
  ELEMENT_KIND,
  type DiagramSelection,
  type DiagramToHost,
  type HostToProperties,
} from '../shared/protocol.js';
import type { EditCommand } from './commands.js';
import { ERROR_EDIT_PREFIX, ERROR_NO_PARSER, RECORDS_PAGE_SIZE, STYLE_TAG, WINDOW_MESSAGE_EVENT } from './constants.js';
import { InspectorView } from './inspector.js';
import { inspectorTextFor } from './inspector-i18n.js';
import { INSPECTOR_STYLESHEET } from './inspector-styles.js';
import { PatchQueue } from './patch-queue.js';
import type { DbmParser, SceneSession } from './scene-types.js';
import { installThemeTokens, type ThemeDocument } from './theme-tokens.js';

export interface PropertiesVsCodeApi {
  postMessage(message: DiagramToHost): void;
}

export interface PropertiesWindow extends Pick<Window, 'addEventListener'> {
  DbModelingParser?: DbmParser;
}

declare function acquireVsCodeApi(): PropertiesVsCodeApi;

interface ActiveDoc {
  documentId: string;
  version: number;
  source: string;
  selection: DiagramSelection | null;
}

/**
 * Entrada própria da view Properties (ticket 13, `dist/properties.js`).
 * Recebe `properties_state` do host, analisa com `dbml-wasm`, renderiza o `InspectorView`
 * reutilizado do ticket 10 e devolve edições como `apply_patch` ao documento ativo.
 * Nunca fala direto com o webview do diagrama.
 */
export class PropertiesApp {
  private doc: ActiveDoc | undefined;
  private session: SceneSession | undefined;
  private palette: readonly string[] = [];
  private readonly view: InspectorView;
  private readonly queue: PatchQueue;

  constructor(
    private readonly root: HTMLElement,
    private readonly host: PropertiesVsCodeApi,
    private readonly win: PropertiesWindow,
    private readonly parser?: DbmParser
  ) {
    this.view = new InspectorView(
      root.ownerDocument,
      {
        onCommand: (command) => this.submitCommand(command),
        canApply: (command) => this.canApply(command),
        onNewTable: () => this.host.postMessage({ command: DIAGRAM_COMMAND.NEW_TABLE }),
        onImportSql: () => this.host.postMessage({ command: DIAGRAM_COMMAND.IMPORT_SQL }),
      },
      inspectorTextFor(root.ownerDocument.documentElement?.lang ?? '')
    );

    this.queue = new PatchQueue({
      apply: (source, command) => this.requireParser().apply_command(source, command),
      state: {
        read: () => (this.doc ? { source: this.doc.source, version: this.doc.version } : undefined),
        write: (next) => {
          if (this.doc) this.doc = { ...this.doc, ...next };
        },
      },
      post: (message) => this.host.postMessage(message),
      onApplied: () => this.render(),
      onError: (message) => console.error(ERROR_EDIT_PREFIX + message),
    });
  }

  start(): void {
    const style = this.root.ownerDocument.createElement(STYLE_TAG);
    style.textContent = INSPECTOR_STYLESHEET;
    this.root.replaceChildren(style, this.view.element);
    this.render();
    this.win.addEventListener(WINDOW_MESSAGE_EVENT, (event: MessageEvent) => this.onMessage(event.data));
    this.host.postMessage({ command: DIAGRAM_COMMAND.READY });
  }

  private onMessage(raw: unknown): void {
    if (typeof raw !== 'object' || raw === null) return;
    const message = raw as HostToProperties;
    if (message.type === DIAGRAM_EVENT.PROPERTIES_STATE) {
      if (message.documentId === null) {
        this.doc = undefined;
      } else {
        this.doc = {
          documentId: message.documentId,
          version: message.version,
          source: message.source,
          selection: message.selection,
        };
      }
      this.render();
    } else if (message.type === DIAGRAM_EVENT.RESULT) {
      this.queue.handleResult(message);
    }
  }

  private submitCommand(command: EditCommand): void {
    if (!this.doc) return;
    this.queue.submit({
      command,
      after: (patch) => {
        if (!this.doc) return;
        if (patch.renamed_table) {
          this.doc = { ...this.doc, selection: { kind: ELEMENT_KIND.TABLE, name: patch.renamed_table[1] } };
        } else if (patch.renamed_enum) {
          this.doc = { ...this.doc, selection: { kind: ELEMENT_KIND.ENUM, name: patch.renamed_enum[1] } };
        }
      },
    });
  }

  /** Testa o comando no texto atual, sem enviar nada. */
  private canApply(command: EditCommand): boolean {
    if (!this.doc) return false;
    try {
      this.requireParser().apply_command(this.doc.source, command);
      return true;
    } catch {
      return false;
    }
  }

  private requireParser(): DbmParser {
    const p = this.parser ?? this.win.DbModelingParser;
    if (!p) throw new Error(ERROR_NO_PARSER);
    return p;
  }

  private render(): void {
    if (!this.doc || !this.doc.selection) {
      this.view.render({ schema: undefined, selection: null, palette: this.palette });
      return;
    }
    const parser = this.parser ?? this.win.DbModelingParser;
    if (!parser) {
      this.view.render({ schema: undefined, selection: null, palette: [] });
      return;
    }
    if (!this.session) {
      this.session = new parser.Session();
      this.palette = parser.table_colors();
    }
    const { source } = this.doc;
    const analysis = this.session.analyze(source);
    this.view.render({
      schema: analysis.schema,
      selection: this.doc.selection,
      palette: this.palette,
      queryRecords: (table) => parser.query_records?.(source, table, 0, RECORDS_PAGE_SIZE) ?? null,
      fkTarget: parser.fk_target ? (table, column) => parser.fk_target!(source, table, column) : undefined,
    });
  }
}

if (typeof document !== 'undefined' && typeof acquireVsCodeApi === 'function') {
  const root = document.getElementById(DIAGRAM_ROOT_ID);
  if (root) {
    installThemeTokens(document as unknown as ThemeDocument);
    new PropertiesApp(root, acquireVsCodeApi(), window as unknown as PropertiesWindow).start();
  }
}
