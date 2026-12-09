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
        ] {
            assert_ne!(translate(Lang::En, key), key);
            assert_eq!(translate(Lang::PtBr, key), key);
        }
    }
}
