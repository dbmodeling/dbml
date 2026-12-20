//! Comandos semânticos da UI convertidos em patches textuais mínimos.

use crate::line_index::{self, LineIndex};
use crate::types::{Command, TextPatch};

/// Calcula o patch textual mínimo comparando o texto original e o novo texto gerado.
/// Localiza o prefixo comum e o sufixo comum para gerar a edição mais pontual possível.
#[must_use]
pub fn compute_minimal_patch(original: &str, updated: &str, line_index: &LineIndex) -> TextPatch {
    if original == updated {
        let empty_pos = line_index.offset_to_position(original, original.len());
        return TextPatch {
            range: line_index::Range {
                start: empty_pos,
                end: empty_pos,
            },
            byte_start: original.len(),
            byte_end: original.len(),
            new_text: String::new(),
            updated_source: Some(updated.to_string()),
            created_table: None,
            created_tables: Vec::new(),
            created_column: None,
            renamed_table: None,
            created_enum: None,
            renamed_enum: None,
            should_relayout: false,
        };
    }

    let orig_bytes = original.as_bytes();
    let upd_bytes = updated.as_bytes();

    // 1. Encontra o prefixo comum mais longo a nível de bytes
    let mut prefix_len = 0;
    while prefix_len < orig_bytes.len()
        && prefix_len < upd_bytes.len()
        && orig_bytes[prefix_len] == upd_bytes[prefix_len]
    {
        prefix_len += 1;
    }

    // Garante que o prefixo termine em uma fronteira válida de caractere UTF-8 em ambas as strings
    while prefix_len > 0
        && (!original.is_char_boundary(prefix_len) || !updated.is_char_boundary(prefix_len))
    {
        prefix_len -= 1;
    }

    // 2. Encontra o sufixo comum mais longo a nível de bytes
    let mut orig_suffix = orig_bytes.len();
    let mut upd_suffix = upd_bytes.len();

    while orig_suffix > prefix_len
        && upd_suffix > prefix_len
        && orig_bytes[orig_suffix - 1] == upd_bytes[upd_suffix - 1]
    {
        orig_suffix -= 1;
        upd_suffix -= 1;
    }

    // Garante que o sufixo inicie em uma fronteira válida de caractere UTF-8 em ambas as strings
    while orig_suffix < orig_bytes.len() && !original.is_char_boundary(orig_suffix) {
        orig_suffix += 1;
    }
    while upd_suffix < upd_bytes.len() && !updated.is_char_boundary(upd_suffix) {
        upd_suffix += 1;
    }

    let new_text = updated[prefix_len..upd_suffix].to_string();
    let range = line_index.byte_range_to_range(original, prefix_len..orig_suffix);

    TextPatch {
        range,
        byte_start: prefix_len,
        byte_end: orig_suffix,
        new_text,
        updated_source: Some(updated.to_string()),
        created_table: None,
        created_tables: Vec::new(),
        created_column: None,
        renamed_table: None,
        created_enum: None,
        renamed_enum: None,
        should_relayout: false,
    }
}

/// Efeitos colaterais de um comando que a UI precisa além do texto (seleção, relayout).
#[derive(Default)]
struct PatchMeta {
    created_table: Option<String>,
    created_tables: Vec<(String, String)>,
    created_column: Option<(String, String)>,
    renamed_table: Option<(String, String)>,
    created_enum: Option<String>,
    renamed_enum: Option<(String, String)>,
    should_relayout: bool,
}

pub(crate) fn apply_command_internal(source: &str, command: Command) -> Result<TextPatch, String> {
    let line_index = LineIndex::new(source);
    let mut meta = PatchMeta::default();
    let new_source = apply_table_command(source, command, &mut meta)?;

    let mut patch = compute_minimal_patch(source, &new_source, &line_index);
    patch.created_table = meta.created_table;
    patch.created_tables = meta.created_tables;
    patch.created_column = meta.created_column;
    patch.renamed_table = meta.renamed_table;
    patch.created_enum = meta.created_enum;
    patch.renamed_enum = meta.renamed_enum;
    patch.should_relayout = meta.should_relayout;

    Ok(patch)
}

/// Comandos de tabela e coluna; os demais seguem para [`apply_relation_group_command`].
fn apply_table_command(
    source: &str,
    command: Command,
    meta: &mut PatchMeta,
) -> Result<String, String> {
    Ok(match command {
        Command::AddTable { name } => {
            let table_name =
                name.unwrap_or_else(|| dbml_edit::unique_table_name(source, "new_table"));
            meta.created_table = Some(table_name.clone());
            dbml_edit::add_table(source, &table_name)
        }
        Command::DeleteTable { name } => dbml_edit::delete_table(source, &name),
        Command::DeleteTables { names } => names.iter().fold(source.to_string(), |acc, t| {
            dbml_edit::delete_table(&acc, t)
        }),
        Command::DuplicateTables { names } => {
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let out = dbml_edit::duplicate_tables(source, &refs)
                .ok_or_else(|| "No table to duplicate".to_string())?;
            meta.created_tables = out.tables;
            out.text
        }
        Command::PasteTables { dbml } => {
            let out = dbml_edit::paste_tables(source, &dbml)
                .ok_or_else(|| "No table in the clipboard text".to_string())?;
            meta.created_tables = out.tables;
            out.text
        }
        Command::MoveColumn {
            table,
            column,
            delta,
        } => dbml_edit::move_column(source, &table, &column, delta as isize)
            .map_err(|e| e.to_string())?
            .apply(source),
        Command::RenameTable { old_name, new_name } => {
            if old_name != new_name {
                meta.renamed_table = Some((old_name.clone(), new_name.clone()));
            }
            dbml_edit::rename_table(source, &old_name, &new_name)
        }
        Command::AddColumn { table, name, ty } => {
            let col_name =
                name.unwrap_or_else(|| dbml_edit::unique_column_name(source, &table, "column"));
            let col_ty = ty.unwrap_or_else(|| "varchar(255)".to_string());
            meta.created_column = Some((table.clone(), col_name.clone()));
            dbml_edit::add_column_text(source, &table, &col_name, &col_ty)
                .ok_or_else(|| format!("Table '{table}' not found when adding column"))?
        }
        Command::AddColumnPreset { table, preset } => {
            let preset = dbml_edit::ColumnPreset::from_id(&preset)
                .ok_or_else(|| format!("Unknown column preset '{preset}'"))?;
            dbml_edit::add_column_preset_text(source, &table, preset)
                .ok_or_else(|| format!("Table '{table}' not found when adding preset"))?
        }
        Command::DeleteColumn { table, column } => {
            dbml_edit::delete_column(source, &table, &column)
                .ok_or_else(|| format!("Column '{column}' not found in table '{table}'"))?
        }
        Command::RenameColumn {
            table,
            old_name,
            new_name,
        } => dbml_edit::rename_column(source, &table, &old_name, &new_name)
            .ok_or_else(|| format!("Column '{old_name}' not found in table '{table}'"))?,
        Command::SetColumnType { table, column, ty } => {
            dbml_edit::set_column_type(source, &table, &column, &ty)
                .ok_or_else(|| format!("Column '{column}' not found in table '{table}'"))?
        }
        Command::SetColumnFlag {
            table,
            column,
            flag,
            value,
        } => {
            dbml_edit::set_column_flag(source, &table, &column, &flag, value).ok_or_else(|| {
                format!("Could not toggle flag '{flag}' on column '{column}' in table '{table}'")
            })?
        }
        Command::AddFkRef {
            table,
            column,
            to_table,
        } => dbml_edit::add_fk_ref(source, &table, &column, &to_table)
            .ok_or_else(|| format!("Could not link '{table}.{column}' to table '{to_table}'"))?,
        other => return apply_relation_group_command(source, other, meta),
    })
}

/// Comandos de relação, grupo e metadados de tabela/coluna; enums e índices seguem para
/// [`apply_enum_index_command`].
fn apply_relation_group_command(
    source: &str,
    command: Command,
    meta: &mut PatchMeta,
) -> Result<String, String> {
    Ok(match command {
        // sem coluna de origem: "Ligar tabela" do inspector (cria a FK); com ela: arraste (#307)
        Command::AddRef {
            from_table,
            from_col,
            to_table,
            to_col: _,
        } if from_col.is_empty() => dbml_edit::link_tables(source, &from_table, &to_table),
        Command::AddRef {
            from_table,
            from_col,
            to_table,
            to_col,
        } => dbml_edit::link_columns(
            source,
            (&from_table, &from_col),
            (&to_table, Some(to_col.as_str()).filter(|c| !c.is_empty())),
        )
        .map_err(|e| e.to_string())?,
        Command::DeleteRef {
            from_table,
            from_col,
            to_table,
            to_col,
        } => dbml_edit::delete_ref(source, (&from_table, &from_col), (&to_table, &to_col)),
        Command::CreateJunctionTable {
            left_table,
            right_table,
            junction_name,
        } => {
            let desired = junction_name.unwrap_or_default();
            let resolved_name =
                dbml_edit::resolve_junction_name(source, &left_table, &right_table, &desired);
            let patch = dbml_edit::edit(
                source,
                &dbml_edit::Command::CreateJunctionTable {
                    left_table,
                    right_table,
                    junction_name: desired,
                },
            )
            .map_err(|e| e.to_string())?;
            meta.created_table = Some(resolved_name);
            patch.apply(source)
        }
        Command::UpdateRef {
            from_table,
            from_col,
            to_table,
            to_col,
            kind,
            on_delete,
            on_update,
        } => dbml_edit::update_ref(
            source,
            (&from_table, &from_col),
            (&to_table, &to_col),
            dbml_edit::RefUpdate {
                kind,
                on_delete,
                on_update,
            },
        ),
        Command::GroupTables { name, tables } => {
            meta.should_relayout = true;
            let group_name = name.unwrap_or_else(|| dbml_edit::next_group_name(source));
            let table_refs: Vec<&str> = tables.iter().map(std::string::String::as_str).collect();
            dbml_edit::group_tables(source, &table_refs, &group_name)
        }
        Command::UngroupTable { table } => {
            meta.should_relayout = true;
            dbml_edit::ungroup_table(source, &table)
        }
        Command::UngroupTables { tables } => {
            meta.should_relayout = true;
            tables.iter().fold(source.to_string(), |acc, t| {
                dbml_edit::ungroup_table(&acc, t)
            })
        }
        Command::SetTableColor { table, color } => {
            dbml_edit::set_table_color(source, &table, color.as_deref())
                .ok_or_else(|| format!("Table '{table}' not found when setting color"))?
        }
        Command::SetTableNote { table, note } => {
            let patch = dbml_edit::set_table_note(source, &table, note.as_deref())
                .map_err(|e| e.to_string())?;
            patch.apply(source)
        }
        Command::SetColumnNote {
            table,
            column,
            note,
        } => dbml_edit::set_column_note(source, &table, &column, note.as_deref())
            .ok_or_else(|| format!("Column '{column}' not found in table '{table}'"))?,
        other => return apply_enum_index_command(source, other, meta),
    })
}

/// Comandos de enum e de índice.
fn apply_enum_index_command(
    source: &str,
    command: Command,
    meta: &mut PatchMeta,
) -> Result<String, String> {
    Ok(match command {
        Command::AddEnum { name } => {
            let enum_name = name.unwrap_or_else(|| dbml_edit::unique_enum_name(source, "new_enum"));
            meta.created_enum = Some(enum_name.clone());
            dbml_edit::add_enum(source, &enum_name)
        }
        Command::DeleteEnum { name } => dbml_edit::delete_enum(source, &name),
        Command::RenameEnum { old_name, new_name } => {
            if old_name != new_name {
                meta.renamed_enum = Some((old_name.clone(), new_name.clone()));
            }
            dbml_edit::rename_enum(source, &old_name, &new_name)
        }
        Command::AddEnumValue { enum_name, value } => {
            let val = value.unwrap_or_else(|| "new_value".to_string());
            dbml_edit::add_enum_value(source, &enum_name, &val)
                .ok_or_else(|| format!("Enum '{enum_name}' not found when adding value"))?
        }
        Command::DeleteEnumValue { enum_name, value } => {
            dbml_edit::delete_enum_value(source, &enum_name, &value)
                .ok_or_else(|| format!("Value '{value}' not found in enum '{enum_name}'"))?
        }
        Command::RenameEnumValue {
            enum_name,
            old_value,
            new_value,
        } => dbml_edit::rename_enum_value(source, &enum_name, &old_value, &new_value)
            .ok_or_else(|| format!("Value '{old_value}' not found in enum '{enum_name}'"))?,
        Command::ReorderEnumValue {
            enum_name,
            value,
            up,
        } => dbml_edit::reorder_enum_value(source, &enum_name, &value, up)
            .ok_or_else(|| format!("Could not reorder '{value}' in enum '{enum_name}'"))?,
        Command::SetColumnDefault {
            table,
            column,
            default_value,
        } => dbml_edit::set_column_default(source, &table, &column, default_value.as_deref())
            .ok_or_else(|| format!("Column '{column}' not found in table '{table}'"))?,
        Command::SetColumnCheck {
            table,
            column,
            check,
        } => dbml_edit::set_column_check(source, &table, &column, check.as_deref())
            .ok_or_else(|| format!("Column '{column}' not found in table '{table}'"))?,
        Command::AddIndex { table, index } => dbml_edit::add_index(source, &table, &index)
            .ok_or_else(|| format!("Could not add index to table '{table}'"))?,
        Command::UpdateIndex {
            table,
            index_idx,
            index,
        } => dbml_edit::update_index(source, &table, index_idx, &index)
            .ok_or_else(|| format!("Index #{index_idx} not found in table '{table}'"))?,
        Command::DeleteIndex { table, index_idx } => {
            dbml_edit::delete_index(source, &table, index_idx)
                .ok_or_else(|| format!("Index #{index_idx} not found in table '{table}'"))?
        }
        other => return apply_dbml_2026_command(source, other),
    })
}

/// Comandos de herança, `Records` e propriedades customizadas (DBML 2025–2026).
fn apply_dbml_2026_command(source: &str, command: Command) -> Result<String, String> {
    Ok(match command {
        Command::DeleteInheritedColumn {
            table,
            column,
            from_partial,
        } => dbml_edit::delete_inherited_column(source, &table, &column, from_partial)
            .ok_or_else(|| format!("Column '{column}' not found in table '{table}'"))?,
        Command::AddRecordRow {
            table,
            columns,
            values,
        } => {
            let col_refs: Vec<&str> = columns.iter().map(String::as_str).collect();
            let val_refs: Vec<&str> = values.iter().map(String::as_str).collect();
            dbml_edit::add_record_row(source, &table, &col_refs, &val_refs)
                .ok_or_else(|| format!("Table '{table}' not found when adding record row"))?
        }
        Command::UpdateRecordRow {
            table,
            row_index,
            values,
        } => {
            let val_refs: Vec<&str> = values.iter().map(String::as_str).collect();
            dbml_edit::update_record_row(source, &table, row_index, &val_refs)
                .ok_or_else(|| format!("Record row #{row_index} not found in table '{table}'"))?
        }
        Command::DeleteRecordRow { table, row_index } => {
            dbml_edit::delete_record_row(source, &table, row_index)
                .ok_or_else(|| format!("Record row #{row_index} not found in table '{table}'"))?
        }
        Command::SetCustomProperty {
            target_kind,
            target,
            column,
            key,
            value,
        } => {
            let prop_target = property_target(&target_kind, &target, column.as_deref())?;
            let literal = value.as_deref().map(dbml_edit::property_literal);
            dbml_edit::set_custom_property(source, prop_target, &key, literal.as_deref())
                .ok_or_else(|| format!("Target '{target}' not found for custom property '{key}'"))?
        }
        Command::UpdateRecordCell {
            table,
            row_index,
            column_index,
            input,
        } => dbml_edit::update_record_cell(source, &table, row_index, column_index, &input)
            .ok_or_else(|| format!("Record row #{row_index} not found in table '{table}'"))?,
        Command::AddCustomProperty {
            target_kind,
            target,
            column,
        } => {
            let prop_target = property_target(&target_kind, &target, column.as_deref())?;
            dbml_edit::add_custom_property(source, prop_target)
                .ok_or_else(|| format!("Target '{target}' not found for a new custom property"))?
        }
        Command::RenameCustomProperty {
            target_kind,
            target,
            column,
            old_key,
            new_key,
        } => {
            let prop_target = property_target(&target_kind, &target, column.as_deref())?;
            dbml_edit::rename_custom_property(source, prop_target, &old_key, &new_key).ok_or_else(
                || format!("Cannot rename custom property '{old_key}' to '{new_key}'"),
            )?
        }
        other => return Err(format!("Unhandled command: {other:?}")),
    })
}

fn property_target<'a>(
    kind: &str,
    target: &'a str,
    column: Option<&'a str>,
) -> Result<dbml_edit::PropertyTarget<'a>, String> {
    match kind.to_ascii_lowercase().as_str() {
        "table" => Ok(dbml_edit::PropertyTarget::Table(target)),
        "column" => Ok(dbml_edit::PropertyTarget::Column {
            table: target,
            column: column.unwrap_or_default(),
        }),
        "group" => Ok(dbml_edit::PropertyTarget::Group(target)),
        other => Err(format!("Unsupported property target kind: {other}")),
    }
}
