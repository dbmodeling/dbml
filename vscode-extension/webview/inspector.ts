import { ELEMENT_KIND, type DiagramSelection } from '../shared/protocol.js';
import { refElementName } from '../shared/outline.js';
import {
  addColumn,
  addEnumValue,
  addIndex,
  addRef,
  deleteColumn,
  deleteEnum,
  deleteEnumValue,
  deleteIndex,
  deleteRef,
  deleteTables,
  groupTables,
  renameColumn,
  renameEnum,
  renameEnumValue,
  renameTable,
  reorderEnumValue,
  setColumnCheck,
  setColumnDefault,
  setColumnFlag,
  setColumnNote,
  setColumnType,
  setTableColor,
  setTableNote,
  ungroupTable,
  updateIndex,
  updateRef,
  type EditCommand,
} from './commands.js';
import {
  COLUMN_FLAG,
  COLUMN_FLAGS,
  INDEX_TYPES,
  INPUT_TYPE,
  type InspectorText,
  INSPECTOR_ATTR as A,
  INSPECTOR_CLS as C,
  INSPECTOR_EVENT as E,
  INSPECTOR_METRICS as M,
  INSPECTOR_ROLE as R,
  INSPECTOR_STATE_KEY as SK,
  INSPECTOR_TAG as TAG,
  INSPECTOR_TEXT,
  REF_ACTIONS,
  REF_KINDS,
} from './inspector-constants.js';
import { INSPECTOR_STYLESHEET } from './inspector-styles.js';
import type {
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
}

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

function createEl<K extends keyof HTMLElementTagNameMap>(
  doc: Document,
  tag: K,
  cls?: string,
  text?: string
): HTMLElementTagNameMap[K] {
  const el = doc.createElement(tag);
  if (cls) el.setAttribute('class', cls);
  if (text !== undefined) el.textContent = text;
  return el;
}

/**
 * Corpo reutilizável do inspector (Properties): usado no painel embutido (fase 1) e
 * como entrada própria na Secondary Sidebar (fase 2, ticket 13).
 */
export class InspectorView {
  readonly element: HTMLElement;
  private selectedColumnName: string | undefined;
  private lastSelectionKey = '';
  private lastInput: InspectorInput | undefined;
  private fieldSeq = 0;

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
      this.lastSelectionKey = key;
    }

    const { schema, selection, palette } = input;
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
    newBtn.setAttribute(A.DATA_ACTION, 'new-table');
    newBtn.addEventListener(E.CLICK, () => this.callbacks.onNewTable());

    const importBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_LINK, this.t.EMPTY_IMPORT_SQL);
    importBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    importBtn.setAttribute(A.DATA_ACTION, 'import-sql');
    importBtn.addEventListener(E.CLICK, () => this.callbacks.onImportSql());

    actions.append(newBtn, importBtn);
    box.append(actions);
    this.element.replaceChildren(box);
  }

  // --- Tabela ----------------------------------------------------------------------------------

  private renderTable(table: SchemaTable, schema: SceneAnalysis['schema'], palette: readonly string[]): void {
    const tableName = qualified(table);
    const currentGroup = schema.groups.find((g) => g.tables.includes(tableName) || g.tables.includes(table.name))?.name ?? '';

    const tableSection = createEl(this.doc, TAG.SECTION, C.SECTION);
    tableSection.append(
      this.entityHeader(C.ICON_TABLE, 'table-name', this.t.TABLE_NAME_LABEL, table.name, this.t.TABLE_KIND, (next) => {
        const trimmed = next.trim();
        if (trimmed && trimmed !== table.name) this.callbacks.onCommand(renameTable(tableName, trimmed));
      })
    );

    const groupOptions = [
      { value: '', label: this.t.TABLE_GROUP_NONE },
      ...schema.groups.map((g) => ({ value: g.name, label: g.name })),
    ];
    tableSection.append(
      this.selectField('table-group', this.t.TABLE_GROUP_LABEL, this.t.TABLE_GROUP_DESC, currentGroup, groupOptions, (next) => {
        if (next === currentGroup) return;
        if (!next) this.callbacks.onCommand(ungroupTable(tableName));
        else this.callbacks.onCommand(groupTables([tableName], next));
      })
    );

    tableSection.append(this.colorField(tableName, table.color ?? null, palette));

    tableSection.append(
      this.textareaField('table-note', this.t.TABLE_NOTE_LABEL, undefined, table.note ?? '', this.t.TABLE_NOTE_PLACEHOLDER, (next) => {
        const trimmed = next.trim();
        this.callbacks.onCommand(setTableNote(tableName, trimmed || null));
      })
    );

    const columnsSection = this.renderColumnsSection(tableName, table.columns);
    const indexesSection = this.renderIndexesSection(tableName, table.indexes ?? [], table.columns);

    const actionsSection = createEl(this.doc, TAG.SECTION, C.SECTION);
    const otherTables = schema.tables.map((t) => qualified(t)).filter((n) => n !== tableName);
    if (otherTables.length > 0) {
      actionsSection.append(
        this.selectField(
          'table-add-ref',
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
    delTableBtn.setAttribute(A.DATA_ACTION, 'delete-table');
    delTableBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteTables([tableName])));
    actionsSection.append(delTableBtn);

    this.element.replaceChildren(tableSection, columnsSection, indexesSection, actionsSection);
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
      btn.setAttribute(A.DATA_FIELD, 'table-color');
      btn.setAttribute(A.DATA_COLOR, color);
      btn.style.backgroundColor = color;
      btn.addEventListener(E.CLICK, () => this.callbacks.onCommand(setTableColor(tableName, color)));
      swatches.append(btn);
    }

    const resetBtn = createEl(this.doc, TAG.BUTTON, C.SWATCH_RESET, this.t.TABLE_COLOR_DEFAULT);
    resetBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    resetBtn.setAttribute(A.DATA_FIELD, 'table-color-reset');
    resetBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(setTableColor(tableName, null)));
    swatches.append(resetBtn);

    field.append(swatches);
    return field;
  }

  private renderColumnsSection(tableName: string, columns: readonly SchemaColumn[]): HTMLElement {
    const section = createEl(this.doc, TAG.SECTION, C.SECTION);
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.COLUMNS_SECTION));
    header.append(createEl(this.doc, TAG.SPAN, C.COUNT, String(columns.length)));
    section.append(header);

    const list = createEl(this.doc, TAG.DIV, C.LIST);
    list.setAttribute(A.ROLE, R.LIST);
    if (!this.selectedColumnName || !columns.some((c) => c.name === this.selectedColumnName)) {
      this.selectedColumnName = columns[0]?.name;
    }

    for (const col of columns) {
      const active = col.name === this.selectedColumnName;
      const row = createEl(this.doc, TAG.DIV, active ? `${C.COLUMN_ROW} ${C.LIST_ITEM_ACTIVE}` : C.COLUMN_ROW);
      row.setAttribute(A.ROLE, R.LISTITEM);
      row.setAttribute(A.DATA_ITEM, col.name);

      // A linha inteira é o botão de seleção (foco e Enter pelo teclado); o × de remover fica fora dele.
      const selectBtn = createEl(this.doc, TAG.BUTTON, C.COLUMN_SELECT);
      selectBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      selectBtn.setAttribute(A.DATA_ACTION, 'select-column');
      selectBtn.setAttribute(A.DATA_ITEM, col.name);
      selectBtn.setAttribute(A.ARIA_PRESSED, String(active));
      const pk = createEl(this.doc, TAG.SPAN, col.pk ? `${C.COLUMN_PK} ${C.CODICON} ${C.ICON_KEY}` : C.COLUMN_PK);
      if (col.pk) pk.setAttribute(A.ARIA_LABEL, this.t.COLUMN_PK_LABEL);
      selectBtn.append(
        pk,
        createEl(this.doc, TAG.SPAN, C.COLUMN_NAME, col.name),
        createEl(this.doc, TAG.SPAN, C.COLUMN_TYPE, col.ty)
      );
      selectBtn.addEventListener(E.CLICK, () => {
        this.selectedColumnName = col.name;
        if (this.lastInput) this.render(this.lastInput);
      });

      const delBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.REMOVE_GLYPH);
      delBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      delBtn.setAttribute(A.ARIA_LABEL, `${this.t.DELETE_COLUMN} ${col.name}`);
      delBtn.setAttribute(A.DATA_ACTION, 'delete-column');
      delBtn.setAttribute(A.DATA_ITEM, col.name);
      delBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteColumn(tableName, col.name)));

      row.append(selectBtn, delBtn);
      list.append(row);
    }
    section.append(list);

    const addBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_PRIMARY, this.t.ADD_COLUMN);
    addBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    addBtn.setAttribute(A.DATA_ACTION, 'add-column');
    addBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(addColumn(tableName)));
    section.append(addBtn);

    const selected = columns.find((c) => c.name === this.selectedColumnName);
    if (selected) section.append(this.renderColumnForm(tableName, selected));
    return section;
  }

  private renderColumnForm(tableName: string, col: SchemaColumn): HTMLElement {
    const form = createEl(this.doc, TAG.DIV, C.SUBFORM);
    form.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.COLUMN_SECTION));

    form.append(
      this.textField('column-name', this.t.COLUMN_NAME_LABEL, undefined, col.name, (next) => {
        const trimmed = next.trim();
        if (trimmed && trimmed !== col.name) {
          this.selectedColumnName = trimmed;
          this.callbacks.onCommand(renameColumn(tableName, col.name, trimmed));
        }
      })
    );

    form.append(
      this.textField('column-type', this.t.COLUMN_TYPE_LABEL, this.t.COLUMN_TYPE_DESC, col.ty, (next) => {
        const trimmed = next.trim();
        if (trimmed && trimmed !== col.ty) this.callbacks.onCommand(setColumnType(tableName, col.name, trimmed));
      })
    );

    const flagsField = createEl(this.doc, TAG.DIV, C.FIELD);
    flagsField.append(createEl(this.doc, TAG.SPAN, C.LABEL, this.t.COLUMN_FLAGS_LABEL));
    const flagsRow = createEl(this.doc, TAG.DIV, C.FLAGS);
    const flagValues: Record<string, boolean> = {
      [COLUMN_FLAG.PK]: Boolean(col.pk),
      [COLUMN_FLAG.FK]: Boolean(col.fk),
      [COLUMN_FLAG.NOT_NULL]: Boolean(col.not_null),
      [COLUMN_FLAG.UNIQUE]: Boolean(col.unique),
    };
    for (const flag of COLUMN_FLAGS) {
      const label = createEl(this.doc, TAG.LABEL, C.FLAG);
      const input = createEl(this.doc, TAG.INPUT);
      input.setAttribute(A.TYPE, INPUT_TYPE.CHECKBOX);
      input.setAttribute(A.ARIA_LABEL, flag.ariaLabel);
      input.setAttribute(A.DATA_FIELD, `column-flag-${flag.id}`);
      input.checked = flagValues[flag.id];
      input.addEventListener(E.CHANGE, () => {
        this.callbacks.onCommand(setColumnFlag(tableName, col.name, flag.id, input.checked));
      });
      label.append(input, createEl(this.doc, TAG.SPAN, undefined, flag.label));
      flagsRow.append(label);
    }
    flagsField.append(flagsRow);
    form.append(flagsField);

    form.append(
      this.textField(
        'column-default',
        this.t.COLUMN_DEFAULT_LABEL,
        undefined,
        col.default_value ?? '',
        (next) => this.callbacks.onCommand(setColumnDefault(tableName, col.name, next.trim() || null)),
        this.t.COLUMN_DEFAULT_PLACEHOLDER
      )
    );

    form.append(
      this.textField(
        'column-check',
        this.t.COLUMN_CHECK_LABEL,
        undefined,
        col.check ?? '',
        (next) => this.callbacks.onCommand(setColumnCheck(tableName, col.name, next.trim() || null)),
        this.t.COLUMN_CHECK_PLACEHOLDER
      )
    );

    form.append(
      this.textareaField('column-note', this.t.COLUMN_NOTE_LABEL, undefined, col.note ?? '', this.t.COLUMN_NOTE_PLACEHOLDER, (next) => {
        this.callbacks.onCommand(setColumnNote(tableName, col.name, next.trim() || null));
      })
    );

    return form;
  }

  private renderIndexesSection(tableName: string, indexes: readonly SchemaIndex[], columns: readonly SchemaColumn[]): HTMLElement {
    const section = createEl(this.doc, TAG.SECTION, C.SECTION);
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.INDEXES_SECTION));

    const addBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.ADD_INDEX);
    addBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    addBtn.setAttribute(A.DATA_ACTION, 'add-index');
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
      delBtn.setAttribute(A.DATA_ACTION, 'delete-index');
      delBtn.setAttribute(A.DATA_ITEM, String(i));
      delBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteIndex(tableName, i)));
      topRow.append(delBtn);
      box.append(topRow);

      box.append(
        this.textField(`index-columns-${i}`, this.t.INDEX_COLUMNS_LABEL, this.t.INDEX_COLUMNS_DESC, formatIndexColumns(idx.columns), (next) => {
          const parsed = parseIndexColumns(next);
          if (parsed.length > 0) emit({ columns: parsed });
        })
      );

      box.append(
        this.textField(`index-name-${i}`, this.t.INDEX_NAME_LABEL, undefined, idx.name ?? '', (next) => {
          emit({ name: next.trim() || null });
        })
      );

      box.append(
        this.selectField(`index-type-${i}`, this.t.INDEX_TYPE_LABEL, undefined, idx.index_type ?? '', INDEX_TYPES, (next) => {
          emit({ index_type: next || null });
        })
      );

      const flags = createEl(this.doc, TAG.DIV, C.FLAGS);
      const uniqueWrap = createEl(this.doc, TAG.LABEL, C.FLAG);
      const uniqueInput = createEl(this.doc, TAG.INPUT);
      uniqueInput.setAttribute(A.TYPE, INPUT_TYPE.CHECKBOX);
      uniqueInput.setAttribute(A.DATA_FIELD, `index-unique-${i}`);
      uniqueInput.checked = Boolean(idx.unique);
      uniqueInput.addEventListener(E.CHANGE, () => emit({ unique: uniqueInput.checked }));
      uniqueWrap.append(uniqueInput, createEl(this.doc, TAG.SPAN, undefined, this.t.INDEX_UNIQUE_LABEL));

      const pkWrap = createEl(this.doc, TAG.LABEL, C.FLAG);
      const pkInput = createEl(this.doc, TAG.INPUT);
      pkInput.setAttribute(A.TYPE, INPUT_TYPE.CHECKBOX);
      pkInput.setAttribute(A.DATA_FIELD, `index-pk-${i}`);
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
      this.textField('enum-name', this.t.ENUM_NAME_LABEL, undefined, en.name, (next) => {
        const trimmed = next.trim();
        if (trimmed && trimmed !== en.name) this.callbacks.onCommand(renameEnum(enumName, trimmed));
      })
    );

    const valuesSection = createEl(this.doc, TAG.SECTION, C.SECTION);
    const header = createEl(this.doc, TAG.DIV, C.SECTION_HEADER);
    header.append(createEl(this.doc, TAG.H3, C.SECTION_TITLE, this.t.ENUM_VALUES_SECTION));
    const addBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.ADD_ENUM_VALUE);
    addBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    addBtn.setAttribute(A.DATA_ACTION, 'add-enum-value');
    addBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(addEnumValue(enumName)));
    header.append(addBtn);
    valuesSection.append(header);

    const list = createEl(this.doc, TAG.DIV, C.LIST);
    en.values.forEach((val, idx) => {
      const row = createEl(this.doc, TAG.DIV, C.INLINE_ROW);
      const input = createEl(this.doc, TAG.INPUT, C.INPUT);
      input.setAttribute(A.TYPE, INPUT_TYPE.TEXT);
      input.setAttribute(A.ARIA_LABEL, `${this.t.ENUM_VALUES_SECTION} ${val.name}`);
      input.setAttribute(A.DATA_FIELD, `enum-value-${idx}`);
      input.value = val.name;
      input.addEventListener(E.CHANGE, () => {
        const trimmed = input.value.trim();
        if (trimmed && trimmed !== val.name) this.callbacks.onCommand(renameEnumValue(enumName, val.name, trimmed));
      });

      const upBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.UP_GLYPH);
      upBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      upBtn.setAttribute(A.ARIA_LABEL, `${this.t.MOVE_UP} ${val.name}`);
      upBtn.setAttribute(A.DATA_ACTION, 'reorder-enum-up');
      upBtn.setAttribute(A.DATA_ITEM, val.name);
      upBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(reorderEnumValue(enumName, val.name, true)));

      const downBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.DOWN_GLYPH);
      downBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      downBtn.setAttribute(A.ARIA_LABEL, `${this.t.MOVE_DOWN} ${val.name}`);
      downBtn.setAttribute(A.DATA_ACTION, 'reorder-enum-down');
      downBtn.setAttribute(A.DATA_ITEM, val.name);
      downBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(reorderEnumValue(enumName, val.name, false)));

      const delBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_ICON, this.t.REMOVE_GLYPH);
      delBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
      delBtn.setAttribute(A.ARIA_LABEL, `${this.t.DELETE_ENUM_VALUE} ${val.name}`);
      delBtn.setAttribute(A.DATA_ACTION, 'delete-enum-value');
      delBtn.setAttribute(A.DATA_ITEM, val.name);
      delBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteEnumValue(enumName, val.name)));

      row.append(input, upBtn, downBtn, delBtn);
      list.append(row);
    });
    valuesSection.append(list);

    const delEnumBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.DELETE_ENUM);
    delEnumBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    delEnumBtn.setAttribute(A.DATA_ACTION, 'delete-enum');
    delEnumBtn.addEventListener(E.CLICK, () => this.callbacks.onCommand(deleteEnum(enumName)));
    valuesSection.append(delEnumBtn);

    this.element.replaceChildren(enumSection, valuesSection);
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
      this.selectField('ref-kind', this.t.REF_KIND_LABEL, undefined, currentKind, REF_KINDS, (next) => {
        this.callbacks.onCommand(updateRef(ends, next, currentDelete, currentUpdate));
      })
    );

    section.append(
      this.selectField('ref-on-delete', this.t.REF_ON_DELETE_LABEL, undefined, currentDelete ?? '', REF_ACTIONS, (next) => {
        this.callbacks.onCommand(updateRef(ends, currentKind, next || null, currentUpdate));
      })
    );

    section.append(
      this.selectField('ref-on-update', this.t.REF_ON_UPDATE_LABEL, undefined, currentUpdate ?? '', REF_ACTIONS, (next) => {
        this.callbacks.onCommand(updateRef(ends, currentKind, currentDelete, next || null));
      })
    );

    const delRefBtn = createEl(this.doc, TAG.BUTTON, C.BUTTON_SECONDARY, this.t.DELETE_REF);
    delRefBtn.setAttribute(A.TYPE, INPUT_TYPE.BUTTON);
    delRefBtn.setAttribute(A.DATA_ACTION, 'delete-ref');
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
    input.addEventListener(E.CHANGE, () => onRename(input.value));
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
    placeholder?: string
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
    input.addEventListener(E.CHANGE, () => onCommit(input.value));
    wrap.append(input);
    return wrap;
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
    this.toggleBtn.setAttribute(A.DATA_ACTION, 'toggle-inspector');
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
