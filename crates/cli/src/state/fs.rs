//! Utilitários de sistema de arquivos e de patch do estado: hash, gravação atômica, limpeza de
//! temporários, token de sessão e varredura do workspace.

use anyhow::Context;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

#[must_use]
pub fn compute_hash(content: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

/// Realiza gravação atômica em disco preservando symlinks e permissões (via `atomic-write`).
///
/// # Errors
///
/// Returns an error if writing the temporary file or renaming it to `path` fails.
pub async fn atomic_write(path: &Path, content: &str) -> anyhow::Result<()> {
    let path = path.to_path_buf();
    let bytes = content.as_bytes().to_vec();
    tokio::task::spawn_blocking(move || {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
            && !parent.is_dir()
        {
            anyhow::bail!("Parent directory '{}' does not exist", parent.display());
        }
        atomic_write::atomic_write(&path, &bytes)
            .with_context(|| format!("Failed to write file '{}'", path.display()))
    })
    .await
    .map_err(|e| anyhow::anyhow!("atomic write task failed: {e}"))?
}

/// Idade mínima para um arquivo temporário de gravação atômica ser considerado abandonado
/// (uma gravação em andamento dura milissegundos; outro processo pode estar escrevendo agora).
pub const STALE_TEMP_AGE: std::time::Duration = std::time::Duration::from_secs(60);

/// Reconhece `.<nome>.tmp-<pid>-<seq>` com `<nome>` terminando em `.dbml` ou `.dbml.layout.json`
/// (o padrão criado por [`atomic_write`] para os arquivos que este servidor grava; a comparação
/// é exata de propósito, pois o nome é gerado por nós).
#[allow(clippy::case_sensitive_file_extension_comparisons)]
pub(crate) fn is_atomic_write_leftover(file_name: &str) -> bool {
    let Some(rest) = file_name.strip_prefix('.') else {
        return false;
    };
    let Some((name, suffix)) = rest.rsplit_once(".tmp-") else {
        return false;
    };
    let Some((pid, seq)) = suffix.split_once('-') else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    digits(pid) && digits(seq) && (name.ends_with(".dbml") || name.ends_with(".dbml.layout.json"))
}

/// Remove de `dir` os temporários de gravações atômicas interrompidas (processo morto entre a
/// escrita e o rename) com mais de `min_age`. Devolve quantos foram removidos.
pub async fn clean_stale_temp_files(dir: &Path, min_age: std::time::Duration) -> usize {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return 0;
    };
    let mut removed = 0;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        if !name.to_str().is_some_and(is_atomic_write_leftover) {
            continue;
        }
        let Ok(meta) = entry.metadata().await else {
            continue;
        };
        let old_enough = meta
            .modified()
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age >= min_age);
        if meta.is_file() && old_enough && tokio::fs::remove_file(entry.path()).await.is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Gera o token de sessão desta execução: 128 bits do gerador do sistema operacional em hex.
///
/// # Panics
///
/// Entra em pânico se o sistema operacional não fornecer entropia (o servidor não deve subir
/// sem um token imprevisível).
#[must_use]
pub fn generate_token() -> String {
    use std::fmt::Write as _;
    let mut bytes = [0u8; 16];
    #[expect(
        clippy::expect_used,
        reason = "server refuses to start without OS cryptographic entropy"
    )]
    getrandom::fill(&mut bytes).expect("o sistema operacional não forneceu entropia");
    bytes.iter().fold(String::with_capacity(32), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Aplica um patch textual a `current` no lugar, recusando versão desatualizada ou intervalo
/// inválido. Em caso de erro `current` não é alterado.
///
/// # Errors
///
/// Retorna erro se `current` difere de `expected` ou se `start..end` não é um intervalo válido
/// em fronteiras de caractere.
pub fn patch_in_place(
    current: &mut String,
    expected: &str,
    start: usize,
    end: usize,
    text: &str,
) -> anyhow::Result<()> {
    if current != expected {
        anyhow::bail!("Document changed outside this editor; reload or reconcile changes");
    }
    if start > end
        || end > current.len()
        || !current.is_char_boundary(start)
        || !current.is_char_boundary(end)
    {
        anyhow::bail!("Invalid patch range");
    }
    current.replace_range(start..end, text);
    Ok(())
}

pub(super) async fn scan_dbml_dir(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return out;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("dbml")
            && entry.file_type().await.is_ok_and(|t| t.is_file())
        {
            out.push(p);
        }
    }
    out.sort();
    out
}

pub(super) async fn is_file(path: &Path) -> bool {
    tokio::fs::metadata(path).await.is_ok_and(|m| m.is_file())
}

pub(super) async fn path_exists(path: &Path) -> bool {
    tokio::fs::try_exists(path).await.unwrap_or(false)
}

pub(super) fn layout_path_for(file: &Path) -> PathBuf {
    PathBuf::from(format!("{}.layout.json", file.display()))
}

#[cfg(test)]
mod tests {
    use super::patch_in_place;

    #[test]
    fn rejects_stale_and_invalid_patches() {
        let mut s = String::from("new");
        assert!(patch_in_place(&mut s, "old", 0, 3, "x").is_err());
        assert_eq!(s, "new");
        let mut s = String::from("é");
        assert!(patch_in_place(&mut s, "é", 1, 2, "x").is_err());
        assert_eq!(s, "é");
        patch_in_place(&mut s, "é", 0, 2, "x").unwrap();
        assert_eq!(s, "x");
    }
}
