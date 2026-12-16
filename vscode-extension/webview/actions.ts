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
  { id: ACTION_ID.COPY, label: 'Copiar tabelas', shortLabel: 'Copiar', icon: 'copy', shortcut: 'Ctrl+C' },
  { id: ACTION_ID.CUT, label: 'Recortar tabelas', shortLabel: 'Recortar', icon: 'file-symlink-file', shortcut: 'Ctrl+X' },
  { id: ACTION_ID.PASTE, label: 'Colar tabelas', shortLabel: 'Colar', icon: 'clippy', shortcut: 'Ctrl+V' },
  { id: ACTION_ID.DUPLICATE, label: 'Duplicar tabelas', shortLabel: 'Duplicar', icon: 'files', shortcut: 'Ctrl+D' },
  { id: ACTION_ID.SELECT_ALL, label: 'Selecionar todas as tabelas', shortLabel: 'Selecionar tudo', icon: 'check-all', shortcut: 'Ctrl+A' },
  { id: ACTION_ID.RENAME_SELECTION, label: 'Renomear', shortLabel: 'Renomear', icon: 'edit', shortcut: 'F2' },
  { id: ACTION_ID.UNGROUP_SELECTION, label: 'Desagrupar tabelas selecionadas', shortLabel: 'Desagrupar', icon: 'ungroup-by-ref-type' },
  { id: ACTION_ID.ALIGN_LEFT, label: 'Alinhar à esquerda', shortLabel: 'Esquerda', icon: 'arrow-left' },
  { id: ACTION_ID.ALIGN_CENTER_X, label: 'Centralizar na horizontal', shortLabel: 'Centro H', icon: 'arrow-both' },
  { id: ACTION_ID.ALIGN_RIGHT, label: 'Alinhar à direita', shortLabel: 'Direita', icon: 'arrow-right' },
  { id: ACTION_ID.ALIGN_TOP, label: 'Alinhar ao topo', shortLabel: 'Topo', icon: 'arrow-up' },
  { id: ACTION_ID.ALIGN_CENTER_Y, label: 'Centralizar na vertical', shortLabel: 'Centro V', icon: 'arrow-both' },
  { id: ACTION_ID.ALIGN_BOTTOM, label: 'Alinhar à base', shortLabel: 'Base', icon: 'arrow-down' },
  { id: ACTION_ID.DISTRIBUTE_X, label: 'Distribuir na horizontal', shortLabel: 'Distribuir H', icon: 'ellipsis' },
  { id: ACTION_ID.DISTRIBUTE_Y, label: 'Distribuir na vertical', shortLabel: 'Distribuir V', icon: 'kebab-vertical' },
  { id: ACTION_ID.TOGGLE_CARD_DETAIL, label: 'Alternar detalhe do cartão', shortLabel: 'Detalhe', icon: 'fold', shortcut: 'C' },
  { id: ACTION_ID.TOGGLE_ALL_CARD_DETAIL, label: 'Alternar detalhe de todas as tabelas', shortLabel: 'Detalhe (todas)', icon: 'fold-down' },
  { id: ACTION_ID.TOGGLE_GROUP_COLLAPSE, label: 'Grupo: recolher/expandir', shortLabel: 'Recolher grupo', icon: 'collapse-all', shortcut: 'Shift+K' },
  { id: ACTION_ID.COLLAPSE_ALL_GROUPS, label: 'Grupos: recolher todos', shortLabel: 'Recolher grupos', icon: 'fold-up' },
  { id: ACTION_ID.EXPAND_ALL_GROUPS, label: 'Grupos: expandir todos', shortLabel: 'Expandir grupos', icon: 'expand-all' },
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
