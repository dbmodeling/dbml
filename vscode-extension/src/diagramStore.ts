import type { DiagramOutline, DiagramSelection, DiagramStatus } from '../shared/protocol.js';
import { EDITOR_ID_SEPARATOR } from './constants.js';

/** Último estado informado pelo diagrama de um editor aberto. */
export interface DiagramEditorState {
  /** Id único do editor (um mesmo documento pode ter vários editores). */
  readonly editorId: string;
  readonly documentId: string;
  outline: DiagramOutline | null;
  selection: DiagramSelection | null;
  status: DiagramStatus | null;
}

export const STORE_CHANGE = {
  OPENED: 'opened',
  CLOSED: 'closed',
  ACTIVE: 'active',
  OUTLINE: 'outline',
  SELECTION: 'selection',
  STATUS: 'status',
} as const;
export type StoreChangeKind = (typeof STORE_CHANGE)[keyof typeof STORE_CHANGE];

export interface StoreChange {
  kind: StoreChangeKind;
  editorId: string | undefined;
  /** Estado do editor afetado (no `CLOSED` é o último estado conhecido; `undefined` no `ACTIVE` sem editor). */
  state: DiagramEditorState | undefined;
}

export type StoreListener = (change: StoreChange) => void;

/**
 * Guarda, por editor, o último `outline`/`selection`/`status` enviado pelo diagrama. As views
 * nativas (Schema, Relationships, Properties) e a status bar assinam `onDidChange` e leem `active`.
 * Não depende da API `vscode`: roda em testes puros.
 */
export class DiagramEditorStore {
  private readonly editors = new Map<string, DiagramEditorState>();
  private readonly listeners = new Set<StoreListener>();
  private activeId: string | undefined;
  private sequence = 0;

  /** Registra um editor recém-aberto e devolve o `editorId`. */
  register(documentId: string): string {
    const editorId = `${documentId}${EDITOR_ID_SEPARATOR}${++this.sequence}`;
    const state: DiagramEditorState = { editorId, documentId, outline: null, selection: null, status: null };
    this.editors.set(editorId, state);
    this.emit(STORE_CHANGE.OPENED, state);
    return editorId;
  }

  /** Remove o editor (painel fechado). Se era o ativo, não sobra editor ativo. */
  unregister(editorId: string): void {
    const state = this.editors.get(editorId);
    if (!state) return;
    this.editors.delete(editorId);
    this.emit(STORE_CHANGE.CLOSED, state);
    if (this.activeId === editorId) this.setActive(undefined);
  }

  get(editorId: string): DiagramEditorState | undefined {
    return this.editors.get(editorId);
  }

  /** Editor cujo diagrama está em foco, se houver. */
  get active(): DiagramEditorState | undefined {
    return this.activeId === undefined ? undefined : this.editors.get(this.activeId);
  }

  setActive(editorId: string | undefined): void {
    const next = editorId !== undefined && this.editors.has(editorId) ? editorId : undefined;
    if (next === this.activeId) return;
    this.activeId = next;
    this.emit(STORE_CHANGE.ACTIVE, this.active);
  }

  setOutline(editorId: string, outline: DiagramOutline): void {
    this.patch(editorId, STORE_CHANGE.OUTLINE, (s) => void (s.outline = outline));
  }

  setSelection(editorId: string, selection: DiagramSelection | null): void {
    this.patch(editorId, STORE_CHANGE.SELECTION, (s) => void (s.selection = selection));
  }

  setStatus(editorId: string, status: DiagramStatus): void {
    this.patch(editorId, STORE_CHANGE.STATUS, (s) => void (s.status = status));
  }

  /** Assina mudanças. O retorno remove a assinatura. */
  onDidChange(listener: StoreListener): { dispose(): void } {
    this.listeners.add(listener);
    return { dispose: () => void this.listeners.delete(listener) };
  }

  private patch(editorId: string, kind: StoreChangeKind, apply: (state: DiagramEditorState) => void): void {
    const state = this.editors.get(editorId);
    if (!state) return;
    apply(state);
    this.emit(kind, state);
  }

  private emit(kind: StoreChangeKind, state: DiagramEditorState | undefined): void {
    const change: StoreChange = { kind, editorId: state?.editorId, state };
    for (const listener of [...this.listeners]) listener(change);
  }
}
