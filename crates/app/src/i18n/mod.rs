mod catalog;

use std::sync::atomic::{AtomicBool, Ordering};

use catalog::TRANSLATIONS;

static ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    PtBr,
    En,
}

impl Lang {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pt-BR" => Some(Self::PtBr),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PtBr => "pt-BR",
            Self::En => "en",
        }
    }
}

pub fn system() -> Lang {
    // shortcut: Windows without LANG falls back to English; use a system locale API if one is added.
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    if locale.to_ascii_lowercase().starts_with("pt") {
        Lang::PtBr
    } else {
        Lang::En
    }
}

pub fn set(lang: Lang) {
    ENGLISH.store(lang == Lang::En, Ordering::Relaxed);
}
pub fn current() -> Lang {
    if ENGLISH.load(Ordering::Relaxed) {
        Lang::En
    } else {
        Lang::PtBr
    }
}

/// Translate recognized lint templates while leaving quoted identifiers and unknown messages intact.
pub fn diagnostic(message: &str) -> String {
    if current() == Lang::En {
        return message.to_owned();
    }
    diagnostic_pt(message)
}

fn diagnostic_pt(message: &str) -> String {
    const TEMPLATES: &[(&str, &str)] = &[
        ("Duplicate table `{}`", "Tabela duplicada `{}`"),
        (
            "Duplicate column `{}` in `{}`",
            "Coluna duplicada `{}` em `{}`",
        ),
        ("Column `{}` has no type", "A coluna `{}` não possui tipo"),
        ("`{}` has no primary key", "`{}` não possui chave primária"),
        (
            "Unknown type `{}` on column `{}`",
            "Tipo desconhecido `{}` na coluna `{}`",
        ),
        (
            "Unknown type `{}` on column `{}` (did you mean `{}`?)",
            "Tipo desconhecido `{}` na coluna `{}` (você quis dizer `{}`?)",
        ),
        ("Table `{}` does not exist", "A tabela `{}` não existe"),
        (
            "Column `{}` does not exist in `{}`",
            "A coluna `{}` não existe em `{}`",
        ),
        ("Missing `{` after `Table {}`", "Falta `{` após `Table {}`"),
        (
            "Table `{}` was not closed with `}`",
            "A tabela `{}` não foi fechada com `}`",
        ),
        (
            "Closing bracket `]` without matching `[`",
            "Colchete `]` sem um `[` correspondente",
        ),
        (
            "Missing `]` to close settings",
            "Falta `]` para fechar as configurações",
        ),
        (
            "Empty settings block `[]` on column `{}`",
            "Bloco de configurações `[]` vazio na coluna `{}`",
        ),
        (
            "Incomplete setting: expected `primary key` or `pk`",
            "Configuração incompleta: esperado `primary key` ou `pk`",
        ),
        (
            "Incomplete setting: expected `not null`",
            "Configuração incompleta: esperado `not null`",
        ),
        (
            "Setting `{}:` requires a value on column `{}`",
            "A configuração `{}:` exige um valor na coluna `{}`",
        ),
        (
            "Unknown setting `{}` on column `{}` (expected: pk, fk, not null, unique, increment, default, check, note, ref)",
            "Configuração desconhecida `{}` na coluna `{}` (esperado: pk, fk, not null, unique, increment, default, check, note, ref)",
        ),
        (
            "Referenced column `{}` is neither `pk` nor `unique`",
            "A coluna referenciada `{}` não é `pk` nem `unique`",
        ),
        (
            "Unrecognized construct: `{}`",
            "Construção não reconhecida: `{}`",
        ),
        (
            "Default `{}` is not a value of enum `{}` (expected: {})",
            "O default `{}` não é um valor do enum `{}` (esperado: {})",
        ),
        (
            "FK `{}` ({}) references `{}` ({}): types differ",
            "A FK `{}` ({}) referencia `{}` ({}): os tipos diferem",
        ),
        (
            "Unclosed string starting here",
            "String sem fechar começando aqui",
        ),
        (
            "Unknown keyword `{}`. Did you mean `{}`?",
            "Palavra-chave desconhecida `{}`. Você quis dizer `{}`?",
        ),
    ];
    for (source, target) in TEMPLATES {
        let parts: Vec<_> = source.split("{}").collect();
        let Some(mut rest) = message.strip_prefix(parts[0]) else {
            continue;
        };
        let mut values = Vec::new();
        let mut matched = true;
        for (i, delimiter) in parts.iter().enumerate().skip(1) {
            if i == parts.len() - 1 {
                if let Some(value) = rest.strip_suffix(delimiter) {
                    values.push(value);
                } else {
                    matched = false;
                }
            } else if let Some((value, tail)) = rest.split_once(delimiter) {
                values.push(value);
                rest = tail;
            } else {
                matched = false;
                break;
            }
        }
        if matched {
            let mut pieces = target.split("{}");
            let mut result = pieces.next().unwrap_or_default().to_owned();
            for value in values {
                result.push_str(value);
                result.push_str(pieces.next().unwrap_or_default());
            }
            return result;
        }
    }
    message.to_owned()
}

pub fn t(text: &'static str) -> &'static str {
    translate(current(), text)
}

fn translate(lang: Lang, text: &'static str) -> &'static str {
    if lang == Lang::En {
        TRANSLATIONS
            .iter()
            .find(|(pt, _)| *pt == text)
            .map_or(text, |(_, en)| *en)
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_translation_preserves_technical_details() {
        assert_eq!(
            diagnostic_pt("Unknown type `weird{}` on column `Table`"),
            "Tipo desconhecido `weird{}` na coluna `Table`"
        );
        assert_eq!(
            diagnostic_pt("Duplicate column `a` in `b`"),
            "Coluna duplicada `a` em `b`"
        );
        assert_eq!(
            diagnostic_pt("Unknown type `intt` on column `x` (did you mean `int`?)"),
            "Tipo desconhecido `intt` na coluna `x` (você quis dizer `int`?)"
        );
        assert_eq!(
            diagnostic_pt("Default `zz` is not a value of enum `st` (expected: a, b)"),
            "O default `zz` não é um valor do enum `st` (esperado: a, b)"
        );
        assert_eq!(
            diagnostic_pt("FK `b.a_id` (int) references `a.id` (uuid): types differ"),
            "A FK `b.a_id` (int) referencia `a.id` (uuid): os tipos diferem"
        );
        assert_eq!(
            diagnostic_pt("Unclosed string starting here"),
            "String sem fechar começando aqui"
        );
        assert_eq!(
            diagnostic_pt("Unknown keyword `Tabel`. Did you mean `Table`?"),
            "Palavra-chave desconhecida `Tabel`. Você quis dizer `Table`?"
        );
        assert_eq!(
            diagnostic_pt("unrecognized `Table`"),
            "unrecognized `Table`"
        );
    }

    #[test]
    fn translations_are_unique_nonempty_and_switch() {
        let mut keys = std::collections::HashSet::new();
        for (pt, en) in TRANSLATIONS {
            assert!(keys.insert(pt));
            assert_ne!(*en, "");
        }
        for key in [
            "Arquivo",
            "Editar",
            "Propriedades",
            "Claro",
            "Translúcido",
            "Verificar atualizações",
            crate::updater_ui::KEY_RESTART,
            crate::updater_ui::KEY_FAILED,
            crate::updater_ui::KEY_NOT_WRITABLE,
            crate::updater_ui::KEY_SYSTEM_MANAGED,
            crate::updater_ui::KEY_READY_TO_INSTALL,
            crate::updater_ui::KEY_READY_TO_INSTALL_ARIA,
            crate::updater_ui::KEY_AWAITING_PASSWORD,
            crate::updater_ui::KEY_CANCELLED,
            crate::updater_ui::KEY_CANCELLED_ARIA,
            crate::updater_ui::KEY_VERSION_UNCHANGED,
            crate::updater_ui::KEY_FAILED_OPEN_INSTALLER,
            crate::updater_ui::KEY_FAILED_OPEN_INSTALLER_ARIA,
            crate::updater_ui::KEY_INSTALL_PROMPT,
            crate::updater_ui::KEY_INSTALL_READY_COMMAND,
        ] {
            assert_ne!(translate(Lang::En, key), key);
            assert_eq!(translate(Lang::PtBr, key), key);
        }
    }

    #[test]
    fn bar_layout_texts_have_english_translations() {
        use crate::bars::{RailButton, RailSide, ToolsDock};
        let mut keys: Vec<&'static str> = vec![
            crate::actions::CMD_TOGGLE_TOOLS_COLLAPSED,
            crate::actions::CMD_RESET_BARS_LAYOUT,
        ];
        keys.extend(crate::actions::RAIL_SIDE_COMMANDS.iter().map(|(_, l)| *l));
        keys.extend(crate::actions::TOOLS_DOCK_COMMANDS.iter().map(|(_, l)| *l));
        keys.extend(
            RailButton::ALL
                .iter()
                .flat_map(|b| [b.label(), b.toggle_label()]),
        );
        keys.extend([RailSide::Left.label(), RailSide::Right.label()]);
        keys.extend(ToolsDock::ALL.iter().map(|d| d.label()));
        for key in keys {
            assert_ne!(translate(Lang::En, key), key, "{key}");
        }
    }

    #[test]
    fn p2p_collab_texts_have_english_translations() {
        use crate::constants::*;
        for key in [
            COLLAB_MODE_P2P_RELAY_LABEL,
            COLLAB_MODE_P2P_DIRECT_LABEL,
            COLLAB_P2P_IP_NOTICE,
            COLLAB_TRANSPORT_RTC_LABEL,
            COLLAB_TRANSPORT_CONNECTING_LABEL,
            COLLAB_FORCE_RELAY_LABEL,
            COLLAB_ENABLE_P2P_LABEL,
            COLLAB_INVITE_EDITOR_LABEL,
            COLLAB_INVITE_VIEWER_LABEL,
            COLLAB_COPY_INVITE_LABEL,
            COLLAB_COPY_ANSWER_LABEL,
            COLLAB_ACCEPT_ANSWER_LABEL,
            COLLAB_ANSWER_PLACEHOLDER,
            COLLAB_DIRECT_HOST_HINT,
            COLLAB_DIRECT_GUEST_HINT,
            COLLAB_DIRECT_ACCEPTED_NOTICE,
            COLLAB_ERR_INVITE_USED,
            COLLAB_ERR_INVITE_EXPIRED,
            COLLAB_ERR_INVITE_INVALID,
            COLLAB_ERR_CONNECTION_LOST,
            COLLAB_ERR_DIRECT_RECONNECT_EXHAUSTED,
            COLLAB_DIRECT_RETRYING_LABEL,
            COLLAB_ERR_DIRECT_OTHER,
            GROUP_COLLAB,
            CMD_COLLAB_HOST_P2P,
            CMD_COLLAB_TOGGLE_P2P,
            CMD_COLLAB_FORCE_RELAY,
            CMD_COLLAB_INVITE_DIRECT,
            CMD_COLLAB_ACCEPT_ANSWER,
            CMD_COLLAB_JOIN_ROOM,
        ] {
            assert_ne!(translate(Lang::En, key), key, "sem tradução: {key}");
            assert_eq!(translate(Lang::PtBr, key), key);
        }
    }

    #[test]
    fn group_collapse_texts_have_english_translations() {
        use crate::constants::{
            CMD_GROUP_TOGGLE_COLLAPSE, CMD_GROUPS_COLLAPSE_ALL, CMD_GROUPS_EXPAND_ALL,
            GROUP_BLOCK_ARIA, GROUP_BLOCK_HINT, GROUP_BLOCK_N_TABLES, GROUP_BLOCK_ONE_TABLE,
            GROUP_COLLAPSE_BUTTON_ARIA, GROUP_EXPAND_BUTTON_ARIA, GROUP_LINK_COUNT_ARIA,
            GROUP_LINK_DROP_HINT,
        };
        for key in [
            CMD_GROUP_TOGGLE_COLLAPSE,
            CMD_GROUPS_COLLAPSE_ALL,
            CMD_GROUPS_EXPAND_ALL,
            GROUP_BLOCK_ARIA,
            GROUP_BLOCK_HINT,
            GROUP_BLOCK_N_TABLES,
            GROUP_BLOCK_ONE_TABLE,
            GROUP_COLLAPSE_BUTTON_ARIA,
            GROUP_EXPAND_BUTTON_ARIA,
            GROUP_LINK_COUNT_ARIA,
            GROUP_LINK_DROP_HINT,
        ] {
            assert_ne!(translate(Lang::En, key), key, "sem tradução: {key}");
            assert_eq!(translate(Lang::PtBr, key), key);
        }
    }

    #[test]
    fn canvas_editing_texts_have_english_translations() {
        use crate::actions::{self, ARRANGE_LABELS};
        for (_, key) in ARRANGE_LABELS {
            assert_ne!(translate(Lang::En, key), key, "sem tradução: {key}");
        }
        for key in [
            "Recortar",
            "Selecionar tudo",
            "Alinhar e distribuir",
            "+{} colunas",
            crate::constants::NUDGE_SHORTCUT_LABEL,
        ] {
            assert_ne!(translate(Lang::En, key), key, "sem tradução: {key}");
        }
        for entry in actions::catalog() {
            let action = entry.action.as_ref();
            if action.partial_eq(&actions::CopyTables)
                || action.partial_eq(&actions::CutTables)
                || action.partial_eq(&actions::PasteTables)
                || action.partial_eq(&actions::DuplicateTable)
                || action.partial_eq(&actions::SelectAllTables)
                || action.partial_eq(&actions::CycleDetail)
                || action.partial_eq(&actions::CycleAllDetail)
                || action.partial_eq(&actions::OpenContextMenu)
            {
                assert_ne!(translate(Lang::En, entry.label), entry.label);
                assert_eq!(entry.context, actions::CANVAS, "{}", entry.label);
            }
        }
    }
}
