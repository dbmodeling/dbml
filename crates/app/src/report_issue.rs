//! Link da ação "Reportar problema": abre o formulário de nova issue com versão, sistema e
//! modalidade preenchidos. Só esses três valores entram no link; nada do schema, dos arquivos
//! abertos ou de caminhos (o app não tem telemetria, `SECURITY.md`).

use std::fmt::Write;

use crate::constants::{
    REPORT_ISSUE_BASE_URL, REPORT_ISSUE_KEY_MODALITY, REPORT_ISSUE_KEY_SYSTEM,
    REPORT_ISSUE_KEY_VERSION, REPORT_ISSUE_MODALITY_DESKTOP,
};

/// Codifica um valor de query: mantém os caracteres não reservados (RFC 3986) e escapa o resto.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Monta o link (função pura, testável sem janela).
pub(crate) fn report_issue_url(version: &str, os: &str, arch: &str) -> String {
    let system = format!("{os} {arch}");
    format!(
        "{REPORT_ISSUE_BASE_URL}&{REPORT_ISSUE_KEY_VERSION}={}&{REPORT_ISSUE_KEY_SYSTEM}={}&{REPORT_ISSUE_KEY_MODALITY}={}",
        encode(version),
        encode(&system),
        encode(REPORT_ISSUE_MODALITY_DESKTOP),
    )
}

/// Link com os dados deste app (versão do pacote, SO e arquitetura de compilação).
pub(crate) fn current_report_issue_url() -> String {
    report_issue_url(
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_has_exactly_the_contract_and_encodes_values() {
        assert_eq!(
            report_issue_url("1.0.0-rc.1", "macos", "aarch64"),
            "https://github.com/dbmodeling/dbml/issues/new?template=relatar-problema.yml\
             &versao=1.0.0-rc.1&sistema=macos%20aarch64&modalidade=Desktop"
        );
    }

    #[test]
    fn link_carries_only_the_four_keys_and_nothing_from_the_schema() {
        let url = current_report_issue_url();
        let query = url.split_once('?').unwrap().1;
        let keys: Vec<&str> = query
            .split('&')
            .map(|p| p.split_once('=').unwrap().0)
            .collect();
        assert_eq!(keys, ["template", "versao", "sistema", "modalidade"]);
        assert!(!url.contains("dbml.layout"));
        assert!(!url.contains("secreto.dbml"));
    }

    #[test]
    fn hostile_values_are_escaped() {
        let url = report_issue_url("1&x=2", "a b#c", "é");
        assert!(url.contains("versao=1%26x%3D2"));
        assert!(url.contains("sistema=a%20b%23c%20%C3%A9"));
    }
}
