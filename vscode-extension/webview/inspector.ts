import { ELEMENT_KIND, type DiagramSelection } from '../shared/protocol.js';
import { refElementName } from '../shared/outline.js';
import {
  addColumn,
  addCustomProperty,
  addRecordRow,
  addColumnPreset,
  addEnumValue,
  addIndex,
  addFkRef,
  addRef,
  createJunctionTable,
  deleteColumn,
  deleteEnum,
  deleteEnumValue,
  deleteIndex,
  deleteInheritedColumn,
  deleteRecordRow,
  deleteRef,
  deleteTables,
  groupTables,
  moveColumn,
  renameColumn,
  renameCustomProperty,
  renameEnum,
  renameEnumValue,
  renameTable,
  reorderEnumValue,
  setColumnCheck,
  setColumnDefault,
  setColumnFlag,
  setColumnNote,
  setColumnType,
  setCustomProperty,
  setTableColor,
  setTableNote,
  ungroupTable,
  updateIndex,
  updateRecordCell,
  updateRef,
  type EditCommand,
  type PropertyOwner,
} from './commands.js';
import {
  COLUMN_FLAG,
  COLUMN_FLAGS,
  COLUMN_MOVE,
  COLUMN_PRESETS,
  FK_PICK,
  FK_TARGET_KIND,
  GROUP_NEW_VALUE,
  INDEX_TYPES,
  INPUT_TYPE,
  type InspectorText,
  INSPECTOR_ATTR as A,
  INSPECTOR_CLS as C,
  INSPECTOR_EVENT as E,
  INSPECTOR_KEY as K,
  INSPECTOR_METRICS as M,
  INSPECTOR_ROLE as R,
  INSPECTOR_STATE_KEY as SK,
  INSPECTOR_TAG as TAG,
  INSPECTOR_TEXT,
  REF_ACTIONS,
  REF_KIND_MANY_TO_MANY,
  REF_KIND_SHORT,
  REF_KINDS,
  INSPECTOR_ACTION,
  INSPECTOR_FIELD,
  INSPECTOR_KEY_OF,
} from './inspector-constants.js';
import { createTypeCombobox } from './inspector-combobox.js';
import { createEl } from './inspector-dom.js';
import { INSPECTOR_STYLESHEET } from './inspector-styles.js';
import { isValidIdentifier, usedColumnTypes } from './inspector-types.js';
import type {
  CustomProperty,
  FkTargetResult,
  RecordsPage,
  SceneAnalysis,
  SchemaColumn,
  SchemaEnum,
  SchemaIndex,
  SchemaIndexColumn,
  SchemaRef,
  SchemaTable,
} from './scene-types.js';

export interface InspectorCallbacks {
  onCommand(command: EditCommand): void;
  /** O núcleo aceita o comando? Ausente = assume que sim. */
  canApply?(command: EditCommand): boolean;
  onNewTable(): void;
  onImportSql(): void;
}

export interface InspectorStateHost {
  getState?(): unknown;
  setState?(state: unknown): void;
}

export interface InspectorInput {
  schema: SceneAnalysis['schema'] | undefined;
  selection: DiagramSelection | null;
  palette: readonly string[];
  /** Página de `Records` da tabela; `null` = tabela sem dados de exemplo. */
  queryRecords?(table: string): RecordsPage | null;
  /** Destino da FK de `table.column` (issue 239); ausente = Wasm antigo, delega a `set_column_flag`. */
  fkTarget?(table: string, column: string): FkTargetResult;
}

export type { FkTargetResult };

const qualified = (item: { name: string; schema?: string | null }): string =>
  item.schema ? `${item.schema}.${item.name}` : item.name;

const endpointCols = (end: SchemaRef['from']): string[] =>
  end.columns && end.columns.length > 0 ? end.columns : end.column ? [end.column] : [];

const primaryCol = (end: SchemaRef['from']): string => endpointCols(end)[0] ?? '';

function findRef(refs: readonly SchemaRef[], selectionName: string): SchemaRef | undefined {
  return refs.find((r) => {
    const label = refElementName({
      from: { table: qualified({ name: r.from.table, schema: r.from.schema }), columns: endpointCols(r.from) },
      to: { table: qualified({ name: r.to.table, schema: r.to.schema }), columns: endpointCols(r.to) },
      relation: r.kind,
    });
    return label === selectionName;
  });
}

function formatIndexColumns(cols: readonly SchemaIndexColumn[]): string {
  return cols.map((c) => (c.kind === 'expression' ? `\`${c.value}\`` : c.value)).join(', ');
}

function parseIndexColumns(raw: string): SchemaIndexColumn[] {
  return raw
    .split(',')
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) =>
      part.startsWith('`') && part.endsWith('`') && part.length >= 2
        ? { kind: 'expression', value: part.slice(1, -1) }
        : { kind: 'column', value: part }
    );
}

function clampWidth(width: number): number {
  return Math.max(M.MIN_WIDTH, Math.min(M.MAX_WIDTH, Math.round(width)));
}

/**
 * Corpo reutilizável do inspector (Properties): usado no painel embutido (fase 1) e
 * como entrada própria na Secondary Sidebar (fase 2, ticket 13).
 */
export class InspectorView {
  readonly element: HTMLElement;
  private selectedColumnName: string | undefined;
  private lastSelectionKey = '';
  private lastDraftSelection = '';
  private lastInput: InspectorInput | undefined;
  private fieldSeq = 0;
  /** Esquema da última renderização (enums, tipos usados e relações para os campos). */
  private schema: SceneAnalysis['schema'] | undefined;
  /** "Adicionar coluna" foi clicado: a próxima renderização seleciona a coluna nova. */
  private awaitingNewColumn: string[] | undefined;
  /** Coluna recém-movida: devolve o foco ao botão dela depois da re-renderização. */
  private pendingMovedColumn: { table: string; column: string; up: boolean } | undefined;
  /** Relação N:N cujo nome da tabela associativa está sendo digitado (formulário inline, sem modal). */
  private junctionDraftKey: string | undefined;
  /** Seletor de destino da FK aberto (issue 239): coluna e tabelas candidatas. */
  private fkPick: { table: string; column: string; candidates: string[] } | undefined;
  /** Coluna sem destino possível para a FK: mostra a dica de arrastar. */
  private fkDragHintKey: string | undefined;
  /** Devolve o foco à caixa FK depois de cancelar o seletor com Esc ou Cancelar. */
  private pendingFocusFk = false;
  private fkCheckbox: HTMLInputElement | undefined;

  constructor(
    private readonly doc: Document,
    private readonly callbacks: InspectorCallbacks,
    private readonly t: InspectorText = INSPECTOR_TEXT
  ) {
    this.element = createEl(doc, TAG.DIV, C.BODY);
    this.element.setAttribute(A.ROLE, R.REGION);
    this.element.setAttribute(A.ARIA_LABEL, this.t.PANEL_TITLE);
  }

  /** Atualiza o formulário com o esquema e a seleção atuais. */
  render(input: InspectorInput): void {
    this.lastInput = input;
    const key = input.selection ? `${input.selection.kind}:${input.selection.name}` : '';
    if (key !== this.lastSelectionKey) {
      this.selectedColumnName = undefined;
      this.awaitingNewColumn = undefined;
      this.pendingMovedColumn = undefined;
      this.lastSelectionKey = key;
    }

    const { schema, selection, palette } = input;
    this.schema = schema;
    if (key !== this.lastDraftSelection) {
      this.junctionDraftKey = undefined;
      this.fkPick = undefined;
      this.fkDragHintKey = undefined;
      this.pendingFocusFk = false;
      this.lastDraftSelection = key;
    }
    if (!schema || !selection) {
      this.renderEmpty();
      return;
    }

    if (selection.kind === ELEMENT_KIND.TABLE) {
      const table = schema.tables.find((t) => qualified(t) === selection.name || t.name === selection.name);
      if (table) {
        this.renderTable(table, schema, palette);
        return;
      }
    } else if (selection.kind === ELEMENT_KIND.ENUM) {
      const en = (schema.enums ?? []).find((e) => qualified(e) === selection.name || e.name === selection.name);
      if (en) {
        this.renderEnum(en);
        return;
      }
    } else if (selection.kind === ELEMENT_KIND.REF) {
      const ref = findRef(schema.refs ?? [], selection.name);
      if (ref) {
        this.renderRef(ref, selection.name);
        return;
      }
    }

    this.renderEmpty();
  }

  private nextId(prefix: string): string {
    return `dbm-insp-${prefix}-${++this.fieldSeq}`;
  }

  private renderEmpty(): void {
    const box = createEl(this.doc, TAG.DIV, C.EMPTY);
    box.append(createEl(this.doc, TAG.P, C.EMPTY_TEXT, this.t.EMPTY_HELP));

    const actions = createEl(this.doc, TAG.DIV, C.EMPTY_ACTIONS);
    const newBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_PRIMARY, this.t.EMPTY_NEW_TABLE);
    newBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    newBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.NEW_TABLE);
    newBtn.addEventListener(E.CLICK, () => this.callbacks.onNewTable());

    const importBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_LINK, this.t.EMPTY_IMPORT_SQL);
    importBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    importBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.IMPORT_SQL);
    importBtn.addEventListener(E.CLICK, () => this.callbacks.onImportSql());

    actions.append(newBtn, importBtn);
    box.append(actions);
    this.element.replaceChildren(box);
  }

  // --- Tabela ----------------------------------------------------------------------------------

  private renderTable(table: SchemaTable, schema: SceneAnalysis['schema'], palette: readonly string[]): void {
    this.fkCheckbox = undefined;
    const tableName = qualified(table);
    const group = schema.groups.find((g) => g.tables.includes(tableName) || g.tables.includes(table.name));
    const currentGroup = group?.name ?? '';

    const tableSection = createEl(this.doc, TAG.SECTION, C.SECTION);
    tableSection.append(
      this.entityHeader(C.ICON_TABLE, INSPECTOR_FIELD.TABLE_NAME, this.t.TABLE_NAME_LABEL, table.name, this.t.TABLE_KIND, (next) =>
        this.callbacks.onCommand(renameTable(tableName, next))
      )
    );

    const groupOptions = [
      { value: '', label: this.t.TABLE_GROUP_NONE },
      ...schema.groups.map((g) => ({ value: g.name, label: g.name })),
      ...(currentGroup ? [] : [{ value: GROUP_NEW_VALUE, label: this.t.GROUP_NEW }]),
    ];
    tableSection.append(
      this.selectField(INSPECTOR_FIELD.TABLE_GROUP, this.t.TABLE_GROUP_LABEL, this.t.TABLE_GROUP_DESC, currentGroup, groupOptions, (next) => {
        if (next === currentGroup) return;
        if (next === GROUP_NEW_VALUE) this.callbacks.onCommand(groupTables([tableName], null));
        else if (!next) this.callbacks.onCommand(ungroupTable(tableName));
        else this.callbacks.onCommand(groupTables([tableName], next));
      })
    );

    tableSection.append(this.colorField(tableName, table.color ?? null, palette));

    tableSection.append(
      this.textareaField(INSPECTOR_FIELD.TABLE_NOTE, this.t.TABLE_NOTE_LABEL, undefined, table.note ?? '', this.t.TABLE_NOTE_PLACEHOLDER, (next) => {
        const trimmed = next.trim();
        this.callbacks.onCommand(setTableNote(tableName, trimmed || null));
      })
    );

    const moveButtons = new Map<string, { up: HTMLButtonElement; down: HTMLButtonElement }>();
    const columnsSection = this.renderColumnsSection(tableName, table.columns, moveButtons);
    const indexesSection = this.renderIndexesSection(tableName, table.indexes ?? [], table.columns);
    const relationsSection = this.renderRelationsSection(tableName, schema.refs ?? []);

    const propertiesSection = createEl(this.doc, TAG.SECTION, C.SECTION);
    propertiesSection.append(
      ...this.propertyFields(this.t.PROPERTIES_SECTION, { target_kind: 'table', target: tableName }, table.properties)
    );
    if (group) {
      propertiesSection.append(
        ...this.propertyFields(`${this.t.GROUP_PROPERTIES_SECTION} · ${group.name}`, { target_kind: 'group', target: group.name }, group.properties)
      );
    }
    const recordsSection = this.renderRecordsSection(tableName, table);

    const actionsSection = createEl(this.doc, TAG.SECTION, C.SECTION);
    const otherTables = schema.tables.map((t) => qualified(t)).filter((n) => n !== tableName);
    if (otherTables.length > 0) {
      actionsSection.append(
        this.selectField(
          INSPECTOR_FIELD.TABLE_ADD_REF,
          this.t.LINK_TABLE_LABEL,
          this.t.LINK_TABLE_DESC,
          '',
          [{ value: '', label: this.t.LINK_TABLE_PLACEHOLDER }, ...otherTables.map((n) => ({ value: n, label: n }))],
          (target) => {
            if (target) this.callbacks.onCommand(addRef(tableName, target));
          }
        )
      );
    }
    const delTableBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.DELETE_TABLE);
    delTableBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    delTableBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.DELETE_TABLE);
    delTableBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteTables([tableName])));
    actionsSection.append(delTableBtn);

    this.element.replaceChildren(tableSection, columnsSection, indexesSection, relationsSection, propertiesSection, recordsSection, actionsSection);
    this.focusMovedColumn(tableName, moveButtons);
    this.focusPendingFk();
  }

  /** Restaura o foco ao checkbox de FK quando o seletor de destino é cancelado. */
  private focusPendingFk(): void {
    if (!this.pendingFocusFk) return;
    this.pendingFocusFk = false;
    this.fkCheckbox?.focus();
  }

  /** Depois de mover uma coluna, o foco volta ao botão da mesma coluna (ou ao oposto, se chegou na ponta). */
  private focusMovedColumn(
    tableName: string,
    moveButtons: ReadonlyMap<string, { up: HTMLButtonElement; down: HTMLButtonElement }>
  ): void {
    const moved = this.pendingMovedColumn;
    if (!moved || moved.table !== tableName) return;
    this.pendingMovedColumn = undefined;
    const pair = moveButtons.get(moved.column);
    if (!pair) return;
    const preferred = moved.up ? pair.up : pair.down;
    const fallback = moved.up ? pair.down : pair.up;
    const target = !preferred.disabled ? preferred : !fallback.disabled ? fallback : undefined;
    target?.focus();
  }

  private colorField(tableName: string, current: string | null, palette: readonly string[]): HTMLElement {
    const field = createEl(this.doc, TAG.DIV, C.FIELD);
    field.append(createEl(this.doc, TAG.SPAN, C.LABEL, this.t.TABLE_COLOR_LABEL));

    const swatches = createEl(this.doc, TAG.DIV, C.SWATCHES);
    for (const color of palette) {
      const btn = createEl(this.doc, TAG.BUTTON, current?.toLowerCase() === color.toLowerCase() ? `${C.SWATCH} ${C.SWATCH_ACTIVE}` : C.SWATCH);
      btn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      btn.setAttribute(A.ARIA_LABEL, `${this.t.TABLE_COLOR_LABEL} ${color}`);
      btn.setAttribute(A.ARIA_PRESSED, String(current?.toLowerCase() === color.toLowerCase()));
      btn.setAttribute(A.DATA_FIELD, INSPECTOR_FIELD.TABLE_COLOR);
      btn.setAttribute(A.DATA_COLOR, color);
      btn.style.backgroundColor = color;
      btn.addEventListener(E.CLICK, () => this.callbacks.onCommand(setTableColor(tableName, color)));
      swatches.append(btn);
    }

    const resetBtn = createEl(this.doc, TAG.BUTTON, C.SWATCH_RESET, this.t.TABLE_COLOR_DEFAULT);
    resetBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    resetBtn.setAttribute(A.DATA_FIELD, INSPECTOR_FIELD.TABLE_COLOR_RESET);
    resetBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(setTableColor(tableName, null)));
    swatches.append(resetBtn);

    field.append(swatches);
    return field;
  }

  private renderColumnsSection(
    tableName: string,
    columns: readonly SchemaColumn[],
    moveButtons: Map<string, { up: HTMLButtonElement; down: HTMLButtonElement }>
  ): HTMLElement {
    const section = createEl(this.doc, TAG.SECTION, C.SECTION);
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.COLUMNS_SECTION));
    header.append(createEl(this.doc, TAG.SPAN, C.COUNT, String(columns.length)));
    section.append(header);

    const list = createEl(this.doc, TAG.DIV, C.LIST);
    list.setAttribute(A.ROLE, R.LIST);
    if (this.awaitingNewColumn) {
      const before = this.awaitingNewColumn;
      this.awaitingNewColumn = undefined;
      const added = columns.filter((c) => !before.includes(c.name));
      if (added.length > 0) this.selectedColumnName = added[added.length - 1].name;
    }
    if (!this.selectedColumnName || !columns.some((c) => c.name === this.selectedColumnName)) {
      this.selectedColumnName = columns[0]?.name;
    }

    columns.forEach((col, idx) => {
      const active = col.name === this.selectedColumnName;
      const row = createEl(this.doc, TAG.DIV, active ? `${C.COLUMN_ROW} ${C.LIST_ITEM_ACTIVE}` : C.COLUMN_ROW);
      row.setAttribute(A.ROLE, R.LISTITEM);
      row.setAttribute(A.DATA_ITEM, col.name);

      // A linha inteira é o botão de seleção (foco e Enter pelo teclado); mover e remover ficam fora dele.
      const selectBtn = createEl(this.doc, TAG.BUTTON, C.COLUMN_SELECT);
      selectBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      selectBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.SELECT_COLUMN);
      selectBtn.setAttribute(A.DATA_ITEM, col.name);
      selectBtn.setAttribute(A.ARIA_PRESSED, String(active));
      const fk = !col.pk && this.fkRefs(tableName, col).length > 0;
      const pk = createEl(
        this.doc,
        TAG.SPAN,
        col.pk ? `${C.COLUMN_PK} ${C.CODICON} ${C.ICON_KEY}` : fk ? `${C.COLUMN_PK} ${C.CODICON} ${C.ICON_LINK}` : C.COLUMN_PK
      );
      if (col.pk) pk.setAttribute(A.ARIA_LABEL, this.t.COLUMN_PK_LABEL);
      else if (fk) pk.setAttribute(A.ARIA_LABEL, this.t.COLUMN_FK_LABEL);
      const marks = [col.not_null ? 'NN' : '', col.unique ? 'UQ' : ''].filter(Boolean).join(' ');
      selectBtn.append(pk, createEl(this.doc, TAG.SPAN, C.COLUMN_NAME, col.name));
      if (marks) selectBtn.append(createEl(this.doc, TAG.SPAN, C.COLUMN_MARKS, marks));
      selectBtn.append(createEl(this.doc, TAG.SPAN, C.COLUMN_TYPE, col.ty));
      selectBtn.addEventListener(E.CLICK, () => {
        this.selectedColumnName = col.name;
        if (this.lastInput) this.render(this.lastInput);
      });

      const inherited = Boolean(col.origin);
      const canUp = !inherited && idx > 0 && !columns[idx - 1].origin;
      const canDown = !inherited && idx + 1 < columns.length && !columns[idx + 1].origin;
      const makeMoveBtn = (up: boolean): HTMLButtonElement => {
        const btn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, up ? this.t.UP_GLYPH : this.t.DOWN_GLYPH);
        btn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
        btn.setAttribute(A.ARIA_LABEL, `${up ? this.t.MOVE_UP : this.t.MOVE_DOWN} ${col.name}`);
        btn.setAttribute(A.DATA_ACTION, up ? COLUMN_MOVE.ACT_UP : COLUMN_MOVE.ACT_DOWN);
        btn.setAttribute(A.DATA_ITEM, col.name);
        if (!(up ? canUp : canDown)) {
          btn.disabled = true;
          btn.setAttribute(A.DISABLED, '');
        }
        btn.addEventListener(E.CLICK, () => {
          this.pendingMovedColumn = { table: tableName, column: col.name, up };
          this.callbacks.onCommand(moveColumn(tableName, col.name, up ? COLUMN_MOVE.DELTA_UP : COLUMN_MOVE.DELTA_DOWN));
        });
        return btn;
      };

      const upBtn = makeMoveBtn(true);
      const downBtn = makeMoveBtn(false);
      moveButtons.set(col.name, { up: upBtn, down: downBtn });

      const delBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.REMOVE_GLYPH);
      delBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      delBtn.setAttribute(A.ARIA_LABEL, `${this.t.DELETE_COLUMN} ${col.name}`);
      delBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.DELETE_COLUMN);
      delBtn.setAttribute(A.DATA_ITEM, col.name);
      delBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteColumn(tableName, col.name)));

      row.append(selectBtn, upBtn, downBtn, delBtn);
      list.append(row);
    });
    section.append(list);

    const addBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_PRIMARY, this.t.ADD_COLUMN);
    addBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    addBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.ADD_COLUMN);
    addBtn.addEventListener(E.CLICK, () => {
      this.awaitingNewColumn = columns.map((c) => c.name);
      this.callbacks.onCommand(addColumn(tableName));
    });
    section.append(addBtn);

    const presets = createEl(this.doc, TAG.DIV, C.CHIPS);
    presets.setAttribute(A.ROLE, R.GROUP);
    presets.setAttribute(A.ARIA_LABEL, this.t.COLUMN_PRESETS_LABEL);
    for (const preset of COLUMN_PRESETS) {
      const chip = createEl(this.doc, TAG.BUTTON, C.CHIP, `+ ${preset.label}`);
      chip.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      chip.setAttribute(A.ARIA_LABEL, `${this.t.COLUMN_PRESET_ARIA}: ${preset.label}`);
      chip.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.ADD_PRESET);
      chip.setAttribute(A.DATA_ITEM, preset.id);
      chip.addEventListener(E.CLICK, () => this.callbacks.onCommand(addColumnPreset(tableName, preset.id)));
      presets.append(chip);
    }
    section.append(presets);

    const selected = columns.find((c) => c.name === this.selectedColumnName);
    if (selected) section.append(this.renderColumnForm(tableName, selected));
    return section;
  }

  private renderColumnForm(tableName: string, col: SchemaColumn): HTMLElement {
    const form = createEl(this.doc, TAG.DIV, C.SUBFORM);
    form.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.COLUMN_SECTION));

    form.append(
      this.textField(
        INSPECTOR_FIELD.COLUMN_NAME,
        this.t.COLUMN_NAME_LABEL,
        undefined,
        col.name,
        (next) => {
          this.selectedColumnName = next;
          this.callbacks.onCommand(renameColumn(tableName, col.name, next));
        },
        undefined,
        true
      )
    );

    form.append(this.typeField(tableName, col));

    const fkRefs = this.fkRefs(tableName, col);
    const flagsField = createEl(this.doc, TAG.DIV, C.FIELD);
    flagsField.append(createEl(this.doc, TAG.SPAN, C.LABEL, this.t.COLUMN_FLAGS_LABEL));
    const flagsRow = createEl(this.doc, TAG.DIV, C.FLAGS);
    const flagValues: Record<string, boolean> = {
      [COLUMN_FLAG.PK]: Boolean(col.pk),
      [COLUMN_FLAG.FK]: Boolean(col.fk) || fkRefs.length > 0,
      [COLUMN_FLAG.NOT_NULL]: Boolean(col.not_null),
      [COLUMN_FLAG.UNIQUE]: Boolean(col.unique),
    };
    for (const flag of COLUMN_FLAGS) {
      const label = createEl(this.doc, TAG.LABEL, C.FLAG);
      const input = createEl(this.doc, TAG.INPUT);
      input.setAttribute(A.TYPE, INPUT_TYPE.CHECKBOX);
      input.setAttribute(A.ARIA_LABEL, flag.ariaLabel);
      input.setAttribute(A.DATA_FIELD, INSPECTOR_KEY_OF.columnFlag(flag.id));
      input.checked = flagValues[flag.id];
      if (flag.id === COLUMN_FLAG.FK) this.fkCheckbox = input;
      input.addEventListener(E.CHANGE, () => {
        // Desligar a FK exclui a relação (e a coluna FK vinculada), como no Desktop.
        if (flag.id === COLUMN_FLAG.FK && !input.checked && fkRefs.length > 0) {
          this.callbacks.onCommand(deleteRef(this.refEnds(fkRefs[0])));
          return;
        }
        if (flag.id === COLUMN_FLAG.FK && input.checked) {
          this.startFkLink(tableName, col.name);
          return;
        }
        this.callbacks.onCommand(setColumnFlag(tableName, col.name, flag.id, input.checked));
      });
      label.append(input, createEl(this.doc, TAG.SPAN, undefined, flag.label));
      flagsRow.append(label);
    }
    flagsField.append(flagsRow);
    if (fkRefs.length > 0) flagsField.append(createEl(this.doc, TAG.SPAN, C.HINT, this.t.COLUMN_FK_HINT));
    const pick = this.fkPick;
    if (pick && pick.table === tableName && pick.column === col.name) flagsField.append(this.fkPickBlock(pick));
    else if (this.fkDragHintKey === `${tableName}:${col.name}`) {
      flagsField.append(createEl(this.doc, TAG.SPAN, C.HINT, this.t.FK_PICK_DRAG_HINT));
    }
    form.append(flagsField);

    if (fkRefs.length > 0) {
      const target = this.refEnds(fkRefs[0]);
      form.append(this.readonlyField(INSPECTOR_FIELD.COLUMN_REFERENCES, this.t.COLUMN_REFERENCES_LABEL, `${target.toTable}.${target.toCol}`));
    }

    form.append(
      this.textField(
        INSPECTOR_FIELD.COLUMN_DEFAULT,
        this.t.COLUMN_DEFAULT_LABEL,
        undefined,
        col.default_value ?? '',
        (next) => this.callbacks.onCommand(setColumnDefault(tableName, col.name, next.trim() || null)),
        this.t.COLUMN_DEFAULT_PLACEHOLDER
      )
    );

    form.append(
      this.textField(
        INSPECTOR_FIELD.COLUMN_CHECK,
        this.t.COLUMN_CHECK_LABEL,
        undefined,
        col.check ?? '',
        (next) => this.callbacks.onCommand(setColumnCheck(tableName, col.name, next.trim() || null)),
        this.t.COLUMN_CHECK_PLACEHOLDER
      )
    );

    form.append(
      this.textareaField(INSPECTOR_FIELD.COLUMN_NOTE, this.t.COLUMN_NOTE_LABEL, undefined, col.note ?? '', this.t.COLUMN_NOTE_PLACEHOLDER, (next) => {
        this.callbacks.onCommand(setColumnNote(tableName, col.name, next.trim() || null));
      })
    );

    const owner: PropertyOwner = { target_kind: 'column', target: tableName, column: col.name };
    form.append(...this.propertyFields(this.t.PROPERTIES_SECTION, owner, col.properties));

    if (col.origin) {
      form.append(this.readonlyField(INSPECTOR_FIELD.COLUMN_ORIGIN, this.t.COLUMN_ORIGIN_LABEL, `~${col.origin}`));
      const row = createEl(this.doc, TAG.DIV, C.INLINE_ROW);
      for (const [label, action, fromPartial] of [
        [this.t.DELETE_FROM_PARTIAL, INSPECTOR_ACTION.DELETE_FROM_PARTIAL, true],
        [this.t.HIDE_ONLY_HERE, INSPECTOR_ACTION.HIDE_INHERITED, false],
      ] as const) {
        row.append(
          this.button(C.BUTTON_SECONDARY, label, action, () =>
            this.callbacks.onCommand(deleteInheritedColumn(tableName, col.name, fromPartial))
          )
        );
      }
      form.append(row);
    }

    return form;
  }

  private button(cls: string, text: string, action: string, onClick: () => void, ariaLabel?: string): HTMLElement {
    const btn = createEl(this.doc, TAG.BUTTON, cls, text);
    btn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    btn.setAttribute(A.DATA_ACTION, action);
    if (ariaLabel) btn.setAttribute(A.ARIA_LABEL, ariaLabel);
    btn.addEventListener(E.CLICK, onClick);
    return btn;
  }

  private inlineInput(fieldKey: string, item: string, ariaLabel: string, value: string): HTMLInputElement {
    const input = createEl(this.doc, TAG.INPUT, C.INPUT);
    input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
    input.setAttribute(A.DATA_FIELD, fieldKey);
    input.setAttribute(A.DATA_ITEM, item);
    input.setAttribute(A.ARIA_LABEL, ariaLabel);
    input.value = value;
    return input;
  }

  /** Propriedades customizadas de uma tabela, coluna ou grupo: chave e valor editáveis no lugar. */
  private propertyFields(title: string, owner: PropertyOwner, props: Record<string, CustomProperty> = {}): HTMLElement[] {
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(
      createEl(this.doc, TAG.H3, C.SECTION_TITLE, title),
      this.button(C.BUTTON_SECONDARY, this.t.ADD_PROPERTY, INSPECTOR_KEY_OF.addProperty(owner.target_kind), () =>
        this.callbacks.onCommand(addCustomProperty(owner))
      )
    );
    const entries = Object.values(props);
    if (entries.length === 0) return [header, createEl(this.doc, TAG.SPAN, C.DESC, this.t.PROPERTIES_EMPTY)];
    const rows = entries.map((prop) => {
      const wrap = createEl(this.doc, TAG.DIV, C.FIELD);
      const row = createEl(this.doc, TAG.DIV, C.INLINE_ROW);
      const key = this.inlineInput(INSPECTOR_KEY_OF.propertyKey(owner.target_kind), prop.key, this.t.PROPERTY_KEY_LABEL, prop.key);
      const rename = (next: string): EditCommand => renameCustomProperty(owner, prop.key, next);
      key.addEventListener(E.CHANGE, () =>
        this.commitName(key, wrap, prop.key, (next) => this.callbacks.onCommand(rename(next)), {
          valid: (next) => this.callbacks.canApply?.(rename(next)) ?? true,
          message: this.t.INVALID_PROPERTY_KEY,
        })
      );
      const value = this.inlineInput(INSPECTOR_KEY_OF.propertyValue(owner.target_kind), prop.key, `${this.t.PROPERTY_VALUE_LABEL} ${prop.key}`, prop.value);
      value.addEventListener(E.CHANGE, () => this.callbacks.onCommand(setCustomProperty(owner, prop.key, value.value.trim())));
      row.append(
        key,
        value,
        this.button(
          C.BUTTON_ICON,
          this.t.REMOVE_GLYPH,
          INSPECTOR_KEY_OF.deleteProperty(owner.target_kind),
          () => this.callbacks.onCommand(setCustomProperty(owner, prop.key, null)),
          `${this.t.DELETE_PROPERTY} ${prop.key}`
        )
      );
      wrap.append(row);
      return wrap;
    });
    return [header, ...rows];
  }

  /** `Records` da tabela: cada linha é um bloco com uma célula editável por coluna. */
  private renderRecordsSection(tableName: string, table: SchemaTable): HTMLElement {
    const section = createEl(this.doc, TAG.SECTION, C.SECTION);
    const page = this.lastInput?.queryRecords?.(tableName) ?? null;
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(
      createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.RECORDS_SECTION),
      createEl(this.doc, TAG.SPAN, C.COUNT, String(page?.total_rows ?? 0)),
      this.button(C.BUTTON_SECONDARY, this.t.ADD_RECORD, INSPECTOR_ACTION.ADD_RECORD, () =>
        this.callbacks.onCommand(addRecordRow(tableName, table.columns.map((c) => c.name)))
      )
    );
    section.append(header);
    if (!page) {
      section.append(createEl(this.doc, TAG.SPAN, C.DESC, this.t.RECORDS_EMPTY));
      return section;
    }
    page.literals.forEach((literals, ri) => {
      const box = createEl(this.doc, TAG.DIV, C.SUBFORM);
      const top = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
      top.append(
        createEl(this.doc, TAG.SPAN, C.DESC, `#${ri + 1}`),
        this.button(
          C.BUTTON_ICON,
          this.t.REMOVE_GLYPH,
          INSPECTOR_ACTION.DELETE_RECORD,
          () => this.callbacks.onCommand(deleteRecordRow(tableName, ri)),
          `${this.t.DELETE_RECORD} ${ri + 1}`
        )
      );
      box.append(top);
      page.columns.forEach((name, ci) => {
        const commit = (next: string): void => this.callbacks.onCommand(updateRecordCell(tableName, ri, ci, next));
        box.append(this.textField(INSPECTOR_KEY_OF.record(ri, ci), name, undefined, literals[ci] ?? '', commit, this.t.RECORD_CELL_PLACEHOLDER));
      });
      section.append(box);
    });
    if (page.total_rows > page.literals.length) section.append(createEl(this.doc, TAG.SPAN, C.HINT, this.t.RECORDS_MORE));
    return section;
  }

  private renderIndexesSection(tableName: string, indexes: readonly SchemaIndex[], columns: readonly SchemaColumn[]): HTMLElement {
    const section = createEl(this.doc, TAG.SECTION, C.SECTION);
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.INDEXES_SECTION));

    const addBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.ADD_INDEX);
    addBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    addBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.ADD_INDEX);
    addBtn.addEventListener(E.CLICK, () => {
      const firstCol = columns[0]?.name ?? 'id';
      this.callbacks.onCommand(
        addIndex(tableName, {
          columns: [{ kind: 'column', value: firstCol }],
          unique: false,
          pk: false,
          name: null,
          index_type: null,
        })
      );
    });
    header.append(addBtn);
    section.append(header);
    if (indexes.length === 0) section.append(createEl(this.doc, TAG.SPAN, C.DESC, this.t.INDEXES_EMPTY));

    indexes.forEach((idx, i) => {
      const box = createEl(this.doc, TAG.DIV, C.SUBFORM);
      const emit = (patch: Partial<SchemaIndex>) => {
        this.callbacks.onCommand(
          updateIndex(tableName, i, {
            columns: idx.columns,
            unique: Boolean(idx.unique),
            pk: Boolean(idx.pk),
            name: idx.name ?? null,
            index_type: idx.index_type ?? null,
            ...patch,
          })
        );
      };

      const topRow = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
      topRow.append(createEl(this.doc, TAG.SPAN, C.DESC, `#${i + 1}`));
      const delBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.REMOVE_GLYPH);
      delBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      delBtn.setAttribute(A.ARIA_LABEL, `${this.t.DELETE_INDEX} ${i + 1}`);
      delBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.DELETE_INDEX);
      delBtn.setAttribute(A.DATA_ITEM, String(i));
      delBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteIndex(tableName, i)));
      topRow.append(delBtn);
      box.append(topRow);

      const chipsField = createEl(this.doc, TAG.DIV, C.FIELD);
      chipsField.append(createEl(this.doc, TAG.SPAN, C.LABEL, this.t.INDEX_CHIPS_LABEL));
      const chips = createEl(this.doc, TAG.DIV, C.CHIPS);
      chips.setAttribute(A.ROLE, R.GROUP);
      chips.setAttribute(A.ARIA_LABEL, this.t.INDEX_CHIPS_LABEL);
      for (const col of columns) {
        const on = idx.columns.some((ic) => ic.kind === 'column' && ic.value === col.name);
        const chip = createEl(this.doc, TAG.BUTTON, on ? `${C.CHIP} ${C.CHIP_ON}` : C.CHIP, col.name);
        chip.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
        chip.setAttribute(A.ARIA_PRESSED, String(on));
        chip.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.INDEX_TOGGLE_COLUMN);
        chip.setAttribute(A.DATA_ITEM, col.name);
        chip.addEventListener(E.CLICK, () => {
          const next = on
            ? idx.columns.filter((ic) => !(ic.kind === 'column' && ic.value === col.name))
            : [...idx.columns, { kind: 'column' as const, value: col.name }];
          // um índice sem colunas não existe: a última coluna fica
          if (next.length > 0) emit({ columns: next });
        });
        chips.append(chip);
      }
      chipsField.append(chips);
      box.append(chipsField);

      box.append(
        this.textField(INSPECTOR_KEY_OF.indexColumns(i), this.t.INDEX_COLUMNS_LABEL, this.t.INDEX_COLUMNS_DESC, formatIndexColumns(idx.columns), (next) => {
          const parsed = parseIndexColumns(next);
          if (parsed.length > 0) emit({ columns: parsed });
        })
      );

      box.append(
        this.textField(INSPECTOR_KEY_OF.indexName(i), this.t.INDEX_NAME_LABEL, undefined, idx.name ?? '', (next) => {
          emit({ name: next.trim() || null });
        })
      );

      box.append(
        this.selectField(INSPECTOR_KEY_OF.indexType(i), this.t.INDEX_TYPE_LABEL, undefined, idx.index_type ?? '', INDEX_TYPES, (next) => {
          emit({ index_type: next || null });
        })
      );

      const flags = createEl(this.doc, TAG.DIV, C.FLAGS);
      const uniqueWrap = createEl(this.doc, TAG.LABEL, C.FLAG);
      const uniqueInput = createEl(this.doc, TAG.INPUT);
      uniqueInput.setAttribute(A.TYPE, INPUT_TYPE.CHECKBOX);
      uniqueInput.setAttribute(A.DATA_FIELD, INSPECTOR_KEY_OF.indexUnique(i));
      uniqueInput.checked = Boolean(idx.unique);
      uniqueInput.addEventListener(E.CHANGE, () => emit({ unique: uniqueInput.checked }));
      uniqueWrap.append(uniqueInput, createEl(this.doc, TAG.SPAN, undefined, this.t.INDEX_UNIQUE_LABEL));

      const pkWrap = createEl(this.doc, TAG.LABEL, C.FLAG);
      const pkInput = createEl(this.doc, TAG.INPUT);
      pkInput.setAttribute(A.TYPE, INPUT_TYPE.CHECKBOX);
      pkInput.setAttribute(A.DATA_FIELD, INSPECTOR_KEY_OF.indexPk(i));
      pkInput.checked = Boolean(idx.pk);
      pkInput.addEventListener(E.CHANGE, () => emit({ pk: pkInput.checked }));
      pkWrap.append(pkInput, createEl(this.doc, TAG.SPAN, undefined, this.t.INDEX_PK_LABEL));

      flags.append(uniqueWrap, pkWrap);
      box.append(flags);
      section.append(box);
    });

    return section;
  }

  // --- Enum ------------------------------------------------------------------------------------

  private renderEnum(en: SchemaEnum): void {
    const enumName = qualified(en);
    const enumSection = createEl(this.doc, TAG.SECTION, C.SECTION);
    enumSection.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.ENUM_SECTION));
    enumSection.append(
      this.textField(
        INSPECTOR_FIELD.ENUM_NAME,
        this.t.ENUM_NAME_LABEL,
        undefined,
        en.name,
        (next) => this.callbacks.onCommand(renameEnum(enumName, next)),
        undefined,
        true
      )
    );

    const valuesSection = createEl(this.doc, TAG.SECTION, C.SECTION);
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.ENUM_VALUES_SECTION));
    const addBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.ADD_ENUM_VALUE);
    addBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    addBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.ADD_ENUM_VALUE);
    addBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(addEnumValue(enumName)));
    header.append(addBtn);
    valuesSection.append(header);

    const list = createEl(this.doc, TAG.DIV, C.LIST);
    en.values.forEach((val, idx) => {
      const row = createEl(this.doc, TAG.DIV, C.INLINE_ROW);
      const input = createEl(this.doc, TAG.INPUT, C.INPUT);
      input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
      input.setAttribute(A.ARIA_LABEL, `${this.t.ENUM_VALUES_SECTION} ${val.name}`);
      input.setAttribute(A.DATA_FIELD, INSPECTOR_KEY_OF.enumValue(idx));
      input.value = val.name;
      input.addEventListener(E.CHANGE, () =>
        this.commitName(input, row, val.name, (next) => this.callbacks.onCommand(renameEnumValue(enumName, val.name, next)))
      );

      const upBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.UP_GLYPH);
      upBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      upBtn.setAttribute(A.ARIA_LABEL, `${this.t.MOVE_UP} ${val.name}`);
      upBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.REORDER_ENUM_UP);
      upBtn.setAttribute(A.DATA_ITEM, val.name);
      upBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(reorderEnumValue(enumName, val.name, true)));

      const downBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.DOWN_GLYPH);
      downBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      downBtn.setAttribute(A.ARIA_LABEL, `${this.t.MOVE_DOWN} ${val.name}`);
      downBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.REORDER_ENUM_DOWN);
      downBtn.setAttribute(A.DATA_ITEM, val.name);
      downBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(reorderEnumValue(enumName, val.name, false)));

      const delBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.REMOVE_GLYPH);
      delBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      delBtn.setAttribute(A.ARIA_LABEL, `${this.t.DELETE_ENUM_VALUE} ${val.name}`);
      delBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.DELETE_ENUM_VALUE);
      delBtn.setAttribute(A.DATA_ITEM, val.name);
      delBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteEnumValue(enumName, val.name)));

      row.append(input, upBtn, downBtn, delBtn);
      list.append(row);
    });
    valuesSection.append(list);

    const delEnumBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.DELETE_ENUM);
    delEnumBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    delEnumBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.DELETE_ENUM);
    delEnumBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteEnum(enumName)));
    valuesSection.append(delEnumBtn);

    const usedBy = createEl(this.doc, TAG.SECTION, C.SECTION);
    const usedHeader = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    usedHeader.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.ENUM_REFERENCED_BY));
    const usages = (this.schema?.tables ?? []).flatMap((t) =>
      t.columns.filter((c) => c.ty === en.name || c.ty === enumName || c.ty.endsWith(`.${en.name}`)).map((c) => `${qualified(t)}.${c.name}`)
    );
    usedHeader.append(createEl(this.doc, TAG.SPAN, C.COUNT, String(usages.length)));
    usedBy.append(usedHeader);
    if (usages.length === 0) usedBy.append(createEl(this.doc, TAG.SPAN, C.DESC, this.t.ENUM_NOT_REFERENCED));
    for (const usage of usages) usedBy.append(createEl(this.doc, TAG.DIV, C.MULTI_ROW, usage));

    this.element.replaceChildren(enumSection, valuesSection, usedBy);
  }

  // --- Ref -------------------------------------------------------------------------------------

  private renderRef(ref: SchemaRef, label: string): void {
    const ends = {
      fromTable: qualified({ name: ref.from.table, schema: ref.from.schema }),
      fromCol: primaryCol(ref.from),
      toTable: qualified({ name: ref.to.table, schema: ref.to.schema }),
      toCol: primaryCol(ref.to),
    };
    const currentKind = ref.kind;
    const currentDelete = ref.on_delete ?? null;
    const currentUpdate = ref.on_update ?? null;

    const section = createEl(this.doc, TAG.SECTION, C.SECTION);
    section.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.REF_SECTION));
    section.append(createEl(this.doc, TAG.DIV, C.SUMMARY, label));

    section.append(
      this.selectField(INSPECTOR_FIELD.REF_KIND, this.t.REF_KIND_LABEL, undefined, currentKind, REF_KINDS, (next) => {
        this.callbacks.onCommand(updateRef(ends, next, currentDelete, currentUpdate));
      })
    );

    section.append(
      this.selectField(INSPECTOR_FIELD.REF_ON_DELETE, this.t.REF_ON_DELETE_LABEL, undefined, currentDelete ?? '', REF_ACTIONS, (next) => {
        this.callbacks.onCommand(updateRef(ends, currentKind, next || null, currentUpdate));
      })
    );

    section.append(
      this.selectField(INSPECTOR_FIELD.REF_ON_UPDATE, this.t.REF_ON_UPDATE_LABEL, undefined, currentUpdate ?? '', REF_ACTIONS, (next) => {
        this.callbacks.onCommand(updateRef(ends, currentKind, currentDelete, next || null));
      })
    );

    if (currentKind === REF_KIND_MANY_TO_MANY) section.append(this.junctionBlock(ends));

    const delRefBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.DELETE_REF);
    delRefBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    delRefBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.DELETE_REF);
    delRefBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteRef(ends)));
    section.append(delRefBtn);

    this.element.replaceChildren(section);
  }

  /** Cabeçalho da entidade: ícone, nome editável e o tipo (ex.: `table`), como na tela do Figma. */
  private entityHeader(
    iconClass: string,
    fieldKey: string,
    labelText: string,
    name: string,
    kindText: string,
    onRename: (next: string) => void
  ): HTMLElement {
    const header = createEl(this.doc, TAG.DIV, C.ENTITY_HEADER);
    header.append(createEl(this.doc, TAG.SPAN, `${C.ENTITY_ICON} ${C.CODICON} ${iconClass}`));
    const input = createEl(this.doc, TAG.INPUT, `${C.INPUT} ${C.ENTITY_NAME}`);
    input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
    input.setAttribute(A.ARIA_LABEL, labelText);
    input.setAttribute(A.DATA_FIELD, fieldKey);
    input.value = name;
    input.addEventListener(E.CHANGE, () => this.commitName(input, header, name, onRename));
    header.append(input, createEl(this.doc, TAG.SPAN, C.ENTITY_KIND, kindText));
    return header;
  }

  // --- Campos padrão VS Code -------------------------------------------------------------------

  private textField(
    fieldKey: string,
    labelText: string,
    desc: string | undefined,
    value: string,
    onCommit: (next: string) => void,
    placeholder?: string,
    identifier = false
  ): HTMLElement {
    const id = this.nextId(fieldKey);
    const wrap = createEl(this.doc, TAG.DIV, C.FIELD);
    const label = createEl(this.doc, TAG.LABEL, C.LABEL, labelText);
    label.setAttribute(A.FOR, id);
    wrap.append(label);
    if (desc) wrap.append(createEl(this.doc, TAG.SPAN, C.DESC, desc));

    const input = createEl(this.doc, TAG.INPUT, C.INPUT);
    input.setAttribute(A.ID, id);
    input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
    input.setAttribute(A.DATA_FIELD, fieldKey);
    if (placeholder) input.setAttribute(A.PLACEHOLDER, placeholder);
    input.value = value;
    input.addEventListener(E.CHANGE, () => (identifier ? this.commitName(input, wrap, value, onCommit) : onCommit(input.value)));
    wrap.append(input);
    return wrap;
  }

  /** Campo somente leitura (ex.: destino de uma FK). */
  private readonlyField(fieldKey: string, labelText: string, value: string): HTMLElement {
    const id = this.nextId(fieldKey);
    const wrap = createEl(this.doc, TAG.DIV, C.FIELD);
    const label = createEl(this.doc, TAG.LABEL, C.LABEL, labelText);
    label.setAttribute(A.FOR, id);
    const input = createEl(this.doc, TAG.INPUT, C.INPUT);
    input.setAttribute(A.ID, id);
    input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
    input.setAttribute(A.DATA_FIELD, fieldKey);
    input.setAttribute(A.READONLY, '');
    input.value = value;
    wrap.append(label, input);
    return wrap;
  }

  private readonly errors = new WeakMap<object, HTMLElement>();

  /**
   * Confirma um campo de nome: só letras, números e `_` (como o Desktop). Nome inválido volta ao valor
   * atual e mostra o erro no próprio campo (sem toast nem modal); vazio ou igual ao atual não faz nada.
   */
  private commitName(
    input: HTMLInputElement,
    host: HTMLElement,
    current: string,
    apply: (next: string) => void,
    rule: { valid(next: string): boolean; message: string } = { valid: isValidIdentifier, message: this.t.INVALID_NAME }
  ): void {
    const previous = this.errors.get(input);
    previous?.remove();
    this.errors.delete(input);
    input.removeAttribute(A.ARIA_INVALID);
    input.removeAttribute(A.ARIA_DESCRIBEDBY);

    const next = input.value.trim();
    if (!next || next === current) {
      input.value = current;
      return;
    }
    if (!rule.valid(next)) {
      input.value = current;
      const id = this.nextId('error');
      const error = createEl(this.doc, TAG.DIV, C.ERROR, rule.message);
      error.setAttribute(A.ID, id);
      error.setAttribute(A.ROLE, R.ALERT);
      input.setAttribute(A.ARIA_INVALID, String(true));
      input.setAttribute(A.ARIA_DESCRIBEDBY, id);
      host.append(error);
      this.errors.set(input, error);
      return;
    }
    apply(next);
  }

  /** Campo Tipo: combobox com busca de tipos SQL, enums do esquema e tipos já usados. */
  private typeField(tableName: string, col: SchemaColumn): HTMLElement {
    const id = this.nextId(INSPECTOR_FIELD.COLUMN_TYPE);
    const wrap = createEl(this.doc, TAG.DIV, C.FIELD);
    const label = createEl(this.doc, TAG.LABEL, C.LABEL, this.t.COLUMN_TYPE_LABEL);
    label.setAttribute(A.FOR, id);
    wrap.append(label, createEl(this.doc, TAG.SPAN, C.DESC, this.t.COLUMN_TYPE_DESC));
    wrap.append(
      createTypeCombobox({
        doc: this.doc,
        inputId: id,
        fieldKey: INSPECTOR_FIELD.COLUMN_TYPE,
        value: col.ty,
        text: this.t,
        enums: (this.schema?.enums ?? []).map((e) => qualified(e)),
        used: usedColumnTypes(this.schema?.tables ?? []),
        onCommit: (ty) => this.callbacks.onCommand(setColumnType(tableName, col.name, ty)),
      })
    );
    return wrap;
  }

  private endpointTable(end: SchemaRef['from']): string {
    return qualified({ name: end.table, schema: end.schema });
  }

  private refEnds(ref: SchemaRef): { fromTable: string; fromCol: string; toTable: string; toCol: string } {
    return {
      fromTable: this.endpointTable(ref.from),
      fromCol: primaryCol(ref.from),
      toTable: this.endpointTable(ref.to),
      toCol: primaryCol(ref.to),
    };
  }

  /** Relações que saem desta coluna (a coluna é a FK). */
  private fkRefs(tableName: string, col: SchemaColumn): SchemaRef[] {
    return (this.schema?.refs ?? []).filter((r) => this.endpointTable(r.from) === tableName && endpointCols(r.from).includes(col.name));
  }

  private renderRelationsSection(tableName: string, refs: readonly SchemaRef[]): HTMLElement {
    const section = createEl(this.doc, TAG.SECTION, C.SECTION);
    const mine = refs.filter((r) => this.endpointTable(r.from) === tableName || this.endpointTable(r.to) === tableName);
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.RELATIONS_SECTION));
    header.append(createEl(this.doc, TAG.SPAN, C.COUNT, String(mine.length)));
    section.append(header);
    if (mine.length === 0) section.append(createEl(this.doc, TAG.SPAN, C.DESC, this.t.RELATIONS_EMPTY));

    for (const ref of mine) {
      const ends = this.refEnds(ref);
      const outgoing = ends.fromTable === tableName;
      const row = createEl(this.doc, TAG.DIV, C.RELATION_ROW);
      row.setAttribute(A.ROLE, R.LISTITEM);
      const arrow = createEl(this.doc, TAG.SPAN, `${C.CODICON} ${outgoing ? C.ICON_ARROW_OUT : C.ICON_ARROW_IN}`);
      arrow.setAttribute(A.ARIA_LABEL, outgoing ? this.t.RELATION_OUT : this.t.RELATION_IN);
      const text = outgoing
        ? `${ends.fromCol} → ${ends.toTable}.${ends.toCol}`
        : `${ends.toCol} ← ${ends.fromTable}.${ends.fromCol}`;
      const del = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.REMOVE_GLYPH);
      del.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      del.setAttribute(A.ARIA_LABEL, `${this.t.DELETE_REF_AND_FK}: ${text}`);
      del.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.DELETE_RELATION);
      del.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteRef(ends)));
      row.append(
        arrow,
        createEl(this.doc, TAG.SPAN, C.RELATION_TEXT, text),
        createEl(this.doc, TAG.SPAN, C.RELATION_KIND, REF_KIND_SHORT[ref.kind] ?? ref.kind),
        del
      );
      section.append(row);
    }
    return section;
  }

  /** Tabela associativa de uma relação N:N: botão, nome opcional inline (sem modal) e confirmação. */
  private junctionBlock(ends: { fromTable: string; toTable: string }): HTMLElement {
    const key = `${ends.fromTable}|${ends.toTable}`;
    const block = createEl(this.doc, TAG.DIV, C.FIELD);
    block.append(createEl(this.doc, TAG.SPAN, C.LABEL, this.t.JUNCTION_SECTION));
    const button = (label: string, action: string, cls: string, onClick: () => void): HTMLElement => {
      const b = createEl(this.doc, TAG.BUTTON, cls, label);
      b.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      b.setAttribute(A.DATA_ACTION, action);
      b.addEventListener(E.CLICK, onClick);
      return b;
    };
    const redraw = (): void => {
      if (this.lastInput) this.render(this.lastInput);
    };

    if (this.junctionDraftKey !== key) {
      block.append(
        button(this.t.JUNCTION_CREATE, INSPECTOR_ACTION.JUNCTION_START, C.BUTTON_SECONDARY, () => {
          this.junctionDraftKey = key;
          redraw();
        })
      );
      return block;
    }

    const id = this.nextId(INSPECTOR_FIELD.JUNCTION_NAME);
    const label = createEl(this.doc, TAG.LABEL, C.DESC, this.t.JUNCTION_NAME_LABEL);
    label.setAttribute(A.FOR, id);
    const input = createEl(this.doc, TAG.INPUT, C.INPUT);
    input.setAttribute(A.ID, id);
    input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
    input.setAttribute(A.DATA_FIELD, INSPECTOR_FIELD.JUNCTION_NAME);
    input.setAttribute(A.PLACEHOLDER, this.t.JUNCTION_NAME_PLACEHOLDER);
    input.value = '';
    const confirm = (): void => {
      const raw = input.value.trim();
      // nome opcional, com `schema.tabela`: cada trecho segue a regra de identificador
      if (raw && !raw.split('.').every(isValidIdentifier)) {
        this.commitName(input, block, '', () => undefined);
        return;
      }
      this.junctionDraftKey = undefined;
      this.callbacks.onCommand(createJunctionTable(ends.fromTable, ends.toTable, raw || null));
    };
    input.addEventListener(E.KEY_DOWN, (ev: KeyboardEvent) => {
      if (ev.key === K.ENTER) {
        ev.preventDefault();
        confirm();
      } else if (ev.key === K.ESCAPE) {
        ev.preventDefault();
        this.junctionDraftKey = undefined;
        redraw();
      }
    });
    const row = createEl(this.doc, TAG.DIV, C.INLINE_ROW);
    row.append(
      button(this.t.JUNCTION_CONFIRM, INSPECTOR_ACTION.JUNCTION_CONFIRM, C.BUTTON_PRIMARY, confirm),
      button(this.t.JUNCTION_CANCEL, INSPECTOR_ACTION.JUNCTION_CANCEL, C.BUTTON_SECONDARY, () => {
        this.junctionDraftKey = undefined;
        redraw();
      })
    );
    block.append(label, input, row);
    return block;
  }

  /**
   * Ligar FK (issue 239): o nome indica o destino → `set_column_flag`; senão abre o seletor de tabelas
   * (sem modal); sem candidatas (ou na PK da própria tabela) só mostra a dica de arrastar.
   */
  private startFkLink(table: string, column: string): void {
    const target = this.lastInput?.fkTarget?.(table, column);
    this.fkPick = undefined;
    this.fkDragHintKey = undefined;
    if (!target || target.kind === FK_TARGET_KIND.INFERRED) {
      this.callbacks.onCommand(setColumnFlag(table, column, COLUMN_FLAG.FK, true));
      return;
    }
    if (target.kind === FK_TARGET_KIND.AMBIGUOUS && target.candidates.length > 0) {
      this.fkPick = { table, column, candidates: target.candidates };
    } else {
      this.fkDragHintKey = `${table}:${column}`;
    }
    if (this.lastInput) this.render(this.lastInput);
    if (this.fkPick) {
      this.element
        .querySelector?.<HTMLInputElement>(`[${A.DATA_FIELD}="${FK_PICK.FIELD}"]`)
        ?.focus();
    }
  }

  /** Filtro + uma tabela por botão + Cancelar; Enter escolhe a primeira visível, Esc cancela. */
  private fkPickBlock(pick: { table: string; column: string; candidates: string[] }): HTMLElement {
    const block = createEl(this.doc, TAG.DIV, C.FIELD);
    const redraw = (): void => {
      if (this.lastInput) this.render(this.lastInput);
    };
    const choose = (to: string): void => {
      this.fkPick = undefined;
      this.callbacks.onCommand(addFkRef(pick.table, pick.column, to));
      redraw();
    };
    const cancel = (): void => {
      this.fkPick = undefined;
      this.pendingFocusFk = true;
      redraw();
    };
    const id = this.nextId(FK_PICK.FIELD);
    const label = createEl(this.doc, TAG.LABEL, C.DESC, this.t.FK_PICK_LABEL);
    label.setAttribute(A.FOR, id);
    const input = createEl(this.doc, TAG.INPUT, C.INPUT);
    input.setAttribute(A.ID, id);
    input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
    input.setAttribute(A.DATA_FIELD, FK_PICK.FIELD);
    input.setAttribute(A.PLACEHOLDER, this.t.FK_PICK_PLACEHOLDER);
    input.value = '';
    const options = pick.candidates.map((to) => {
      const b = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, to);
      b.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      b.setAttribute(A.DATA_ACTION, FK_PICK.ACT_CHOOSE);
      b.setAttribute(A.DATA_VALUE, to);
      b.addEventListener(E.CLICK, () => choose(to));
      b.addEventListener(E.KEY_DOWN, (ev: KeyboardEvent) => {
        if (ev.key === K.ESCAPE) {
          ev.preventDefault();
          cancel();
        }
      });
      return { to, b };
    });
    const list = createEl(this.doc, TAG.DIV, C.INLINE_ROW);
    const visible = () => {
      const q = input.value.trim().toLowerCase();
      return options.filter((o) => !q || o.to.toLowerCase().includes(q));
    };
    list.append(...options.map((o) => o.b));
    input.addEventListener(E.INPUT, () => list.replaceChildren(...visible().map((o) => o.b)));
    input.addEventListener(E.KEY_DOWN, (ev: KeyboardEvent) => {
      if (ev.key === K.ENTER) {
        ev.preventDefault();
        const first = visible()[0];
        if (first) choose(first.to);
      } else if (ev.key === K.ARROW_DOWN) {
        ev.preventDefault();
        visible()[0]?.b.focus();
      } else if (ev.key === K.ESCAPE) {
        ev.preventDefault();
        cancel();
      }
    });
    const cancelBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.FK_PICK_CANCEL);
    cancelBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    cancelBtn.setAttribute(A.DATA_ACTION, FK_PICK.ACT_CANCEL);
    cancelBtn.addEventListener(E.CLICK, cancel);
    block.append(label, input, list, cancelBtn);
    return block;
  }

  private textareaField(
    fieldKey: string,
    labelText: string,
    desc: string | undefined,
    value: string,
    placeholder: string,
    onCommit: (next: string) => void
  ): HTMLElement {
    const id = this.nextId(fieldKey);
    const wrap = createEl(this.doc, TAG.DIV, C.FIELD);
    const label = createEl(this.doc, TAG.LABEL, C.LABEL, labelText);
    label.setAttribute(A.FOR, id);
    wrap.append(label);
    if (desc) wrap.append(createEl(this.doc, TAG.SPAN, C.DESC, desc));

    const area = createEl(this.doc, TAG.TEXTAREA, C.TEXTAREA);
    area.setAttribute(A.ID, id);
    area.setAttribute(A.ROWS, String(M.TEXTAREA_ROWS));
    area.setAttribute(A.PLACEHOLDER, placeholder);
    area.setAttribute(A.DATA_FIELD, fieldKey);
    area.value = value;
    area.addEventListener(E.CHANGE, () => onCommit(area.value));
    wrap.append(area);
    return wrap;
  }

  private selectField(
    fieldKey: string,
    labelText: string,
    desc: string | undefined,
    value: string,
    options: ReadonlyArray<{ value: string; label: string }>,
    onCommit: (next: string) => void
  ): HTMLElement {
    const id = this.nextId(fieldKey);
    const wrap = createEl(this.doc, TAG.DIV, C.FIELD);
    const label = createEl(this.doc, TAG.LABEL, C.LABEL, labelText);
    label.setAttribute(A.FOR, id);
    wrap.append(label);
    if (desc) wrap.append(createEl(this.doc, TAG.SPAN, C.DESC, desc));

    const select = createEl(this.doc, TAG.SELECT, C.SELECT);
    select.setAttribute(A.ID, id);
    select.setAttribute(A.DATA_FIELD, fieldKey);
    for (const opt of options) {
      const el = createEl(this.doc, TAG.OPTION, undefined, opt.label);
      el.setAttribute(A.VALUE, opt.value);
      select.append(el);
    }
    select.value = value;
    select.addEventListener(E.CHANGE, () => onCommit(select.value));
    wrap.append(select);
    return wrap;
  }
}

/**
 * Painel recolhível à direita dentro do webview do diagrama (inspector fase 1, ticket 10).
 * Salva largura e estado recolhido via `vscode.setState` / `getState`.
 */
export class InspectorPanel {
  readonly element: HTMLElement;
  readonly view: InspectorView;
  private readonly toggleBtn: HTMLElement;
  private width: number;
  private collapsed: boolean;

  constructor(
    doc: Document,
    private readonly stateHost: InspectorStateHost,
    callbacks: InspectorCallbacks,
    private readonly onLayoutChange?: () => void
  ) {
    const saved = this.readState();
    this.width = saved.width;
    this.collapsed = saved.collapsed;

    this.element = createEl(doc, TAG.ASIDE, C.PANEL);
    this.element.setAttribute(A.ROLE, R.COMPLEMENTARY);
    this.element.setAttribute(A.ARIA_LABEL, INSPECTOR_TEXT.PANEL_TITLE);

    const style = createEl(doc, TAG.STYLE, undefined, INSPECTOR_STYLESHEET);

    const resizer = createEl(doc, TAG.DIV, C.RESIZER);
    resizer.setAttribute(A.ROLE, R.SEPARATOR);
    resizer.setAttribute(A.ARIA_LABEL, INSPECTOR_TEXT.RESIZE_LABEL);
    this.wireResize(resizer);

    const header = createEl(doc, TAG.HEADER, C.HEADER);
    header.append(createEl(doc, TAG.H2, C.HEADER_TITLE, INSPECTOR_TEXT.PANEL_TITLE));

    this.toggleBtn = createEl(doc, TAG.BUTTON, C.TOGGLE);
    this.toggleBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    this.toggleBtn.setAttribute(A.DATA_ACTION, INSPECTOR_ACTION.TOGGLE_INSPECTOR);
    this.toggleBtn.addEventListener(E.CLICK, () => this.setCollapsed(!this.collapsed));
    header.append(this.toggleBtn);

    this.view = new InspectorView(doc, callbacks);
    this.element.append(style, resizer, header, this.view.element);
    this.applyGeometry();
  }

  get currentWidth(): number {
    return this.width;
  }

  get isCollapsed(): boolean {
    return this.collapsed;
  }

  render(input: InspectorInput): void {
    this.view.render(input);
  }

  setWidth(width: number): void {
    this.width = clampWidth(width);
    this.applyGeometry();
    this.persistState();
    this.onLayoutChange?.();
  }

  setCollapsed(collapsed: boolean): void {
    this.collapsed = collapsed;
    this.applyGeometry();
    this.persistState();
    this.onLayoutChange?.();
  }

  private applyGeometry(): void {
    this.element.style.width = `${this.width}px`;
    this.element.classList.toggle(C.PANEL_COLLAPSED, this.collapsed);
    this.toggleBtn.setAttribute(A.ARIA_EXPANDED, String(!this.collapsed));
    this.toggleBtn.setAttribute(A.ARIA_LABEL, this.collapsed ? INSPECTOR_TEXT.TOGGLE_EXPAND : INSPECTOR_TEXT.TOGGLE_COLLAPSE);
    this.toggleBtn.textContent = this.collapsed ? INSPECTOR_TEXT.EXPAND_GLYPH : INSPECTOR_TEXT.COLLAPSE_GLYPH;
  }

  private wireResize(handle: HTMLElement): void {
    let startX = 0;
    let startWidth = this.width;
    let dragging = false;

    handle.addEventListener(E.POINTER_DOWN, (ev: PointerEvent) => {
      dragging = true;
      startX = ev.clientX;
      startWidth = this.width;
      handle.setPointerCapture?.(ev.pointerId);
    });
    handle.addEventListener(E.POINTER_MOVE, (ev: PointerEvent) => {
      if (!dragging) return;
      this.setWidth(startWidth + (startX - ev.clientX));
    });
    handle.addEventListener(E.POINTER_UP, (ev: PointerEvent) => {
      if (!dragging) return;
      dragging = false;
      if (handle.hasPointerCapture?.(ev.pointerId)) handle.releasePointerCapture(ev.pointerId);
    });
  }

  private readState(): { width: number; collapsed: boolean } {
    const raw = this.stateHost.getState?.();
    if (typeof raw !== 'object' || raw === null) return { width: M.DEFAULT_WIDTH, collapsed: false };
    const record = raw as Record<string, unknown>;
    const rawWidth = record[SK.WIDTH];
    const rawCollapsed = record[SK.COLLAPSED];
    const width = typeof rawWidth === 'number' ? clampWidth(rawWidth) : M.DEFAULT_WIDTH;
    const collapsed = typeof rawCollapsed === 'boolean' ? rawCollapsed : false;
    return { width, collapsed };
  }

  private persistState(): void {
    const prev = this.stateHost.getState?.();
    const base = typeof prev === 'object' && prev !== null ? (prev as Record<string, unknown>) : {};
    this.stateHost.setState?.({
      ...base,
      [SK.WIDTH]: this.width,
      [SK.COLLAPSED]: this.collapsed,
    });
  }
}
