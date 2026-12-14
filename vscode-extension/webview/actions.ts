import { ACTION_ID, isActionId, type ActionId } from '../shared/protocol.js';

/** Blocos da barra de ferramentas, separados por um filete. */
export const TOOLBAR_GROUP = {
  TOOLS: 'tools',
  CREATE: 'create',
  LAYOUT: 'layout',
  ZOOM: 'zoom',
} as const;
export type ToolbarGroup = (typeof TOOLBAR_GROUP)[keyof typeof TOOLBAR_GROUP];

/** Descrição de uma ação: o que a barra mostra e o que os atalhos anunciam. */
export interface ActionSpec {
  id: ActionId;
  /** Nome completo (`aria-label` e tooltip). */
  label: string;
  /** Texto do botão enquanto os codicons não estão empacotados. */
  shortLabel: string;
  /** Nome do codicon (sem o prefixo `codicon-`). */
  icon: string;
  /** Atalho de canvas, só para o tooltip (a associação real mora em `keyboard.ts`). */
  shortcut?: string;
  /** Botão da barra; `undefined` = ação sem botão (atalho e palette apenas). */
  group?: ToolbarGroup;
  /** Botão com estado ligado/desligado (`aria-pressed`). */
  toggle?: boolean;
}

/** Ordem aqui é a ordem na barra. */
export const ACTION_SPECS: readonly ActionSpec[] = [
  { id: ACTION_ID.SELECT_TOOL, label: 'Selecionar', shortLabel: 'Selecionar', icon: 'inspect', shortcut: 'V', group: TOOLBAR_GROUP.TOOLS, toggle: true },
  { id: ACTION_ID.HAND_TOOL, label: 'Mão (mover o diagrama)', shortLabel: 'Mão', icon: 'move', shortcut: 'H', group: TOOLBAR_GROUP.TOOLS, toggle: true },
  { id: ACTION_ID.NEW_TABLE, label: 'Nova tabela', shortLabel: 'Tabela', icon: 'table', shortcut: 'T', group: TOOLBAR_GROUP.CREATE },
  { id: ACTION_ID.NEW_ENUM, label: 'Novo enum', shortLabel: 'Enum', icon: 'symbol-enum', shortcut: 'E', group: TOOLBAR_GROUP.CREATE },
  { id: ACTION_ID.GROUP_SELECTION, label: 'Agrupar tabelas selecionadas', shortLabel: 'Agrupar', icon: 'group-by-ref-type', group: TOOLBAR_GROUP.CREATE },
  { id: ACTION_ID.RELAYOUT, label: 'Auto-layout', shortLabel: 'Auto-layout', icon: 'layout', shortcut: 'Ctrl+L', group: TOOLBAR_GROUP.LAYOUT },
  { id: ACTION_ID.FOCUS_MODE, label: 'Modo foco (1 e 2 saltos)', shortLabel: 'Foco', icon: 'target', group: TOOLBAR_GROUP.LAYOUT, toggle: true },
  { id: ACTION_ID.TOGGLE_LINEAGE, label: 'Mostrar/ocultar linhagem', shortLabel: 'Linhagem', icon: 'type-hierarchy', group: TOOLBAR_GROUP.LAYOUT, toggle: true },
  { id: ACTION_ID.ZOOM_OUT, label: 'Diminuir zoom', shortLabel: '−', icon: 'zoom-out', group: TOOLBAR_GROUP.ZOOM },
  { id: ACTION_ID.ZOOM_IN, label: 'Aumentar zoom', shortLabel: '+', icon: 'zoom-in', group: TOOLBAR_GROUP.ZOOM },
  { id: ACTION_ID.ZOOM_FIT, label: 'Ajustar à tela', shortLabel: 'Ajustar', icon: 'screen-full', shortcut: 'Shift+1', group: TOOLBAR_GROUP.ZOOM },
  { id: ACTION_ID.ZOOM_TO_SELECTION, label: 'Focar na seleção', shortLabel: 'Focar', icon: 'search', shortcut: 'F' },
  { id: ACTION_ID.DELETE_SELECTION, label: 'Excluir seleção', shortLabel: 'Excluir', icon: 'trash', shortcut: 'Delete' },
];

export type ActionHandlers = Readonly<Record<ActionId, () => void>>;

/**
 * Registro único de ações do diagrama. A barra, os atalhos de canvas e o `run_action` do host chamam
 * `run(id)`: não existe segundo caminho para executar uma ação.
 */
export class ActionRegistry {
  constructor(private readonly handlers: ActionHandlers) {}

  get specs(): readonly ActionSpec[] {
    return ACTION_SPECS;
  }

  has(id: string): id is ActionId {
    return isActionId(id);
  }

  /** Executa a ação; `false` quando o id não existe (id desconhecido do host é ignorado). */
  run(id: string): boolean {
    if (!isActionId(id)) return false;
    this.handlers[id]();
    return true;
  }
}
