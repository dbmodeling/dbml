//! Diretório privado ao usuário para os downloads: `0700` em Unix (com checagem de dono e recusa
//! de symlinks) e ACL só do usuário (mais o `SYSTEM`) no Windows.

use std::io;
use std::path::Path;
use std::time::SystemTime;

/// Cria `dir` (o pai precisa existir) privado ao usuário atual e o força privado se já existia.
///
/// Delega a [`updater::lock::ensure_private_unix_dir`], que aplica `0700` (e verifica dono/symlink)
/// em Unix e a DACL restrita ao dono + `SYSTEM` no Windows.
///
/// # Errors
/// Erro de E/S ao criar o diretório ou ao aplicar a permissão.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    updater::lock::ensure_private_unix_dir(dir)
}

/// Troca o mtime de uma **pasta**. No Windows, `File::open` numa pasta falha com "Access is
/// denied": o handle exige `FILE_FLAG_BACKUP_SEMANTICS`, e `FILE_WRITE_ATTRIBUTES` basta para a data.
///
/// # Errors
/// Erro de E/S ao abrir a pasta ou ao gravar a data.
pub fn set_dir_modified(dir: &Path, when: SystemTime) -> io::Result<()> {
    #[cfg(windows)]
    let handle = {
        use crate::constants::{WIN_FILE_FLAG_BACKUP_SEMANTICS, WIN_FILE_WRITE_ATTRIBUTES};
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .access_mode(WIN_FILE_WRITE_ATTRIBUTES)
            .custom_flags(WIN_FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)?
    };
    #[cfg(not(windows))]
    let handle = std::fs::File::open(dir)?;
    handle.set_modified(when)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cria_e_aceita_diretorio_ja_existente() {
        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path().join("privado");
        ensure_private_dir(&dir).expect("criar");
        ensure_private_dir(&dir).expect("idempotente");
        assert!(dir.is_dir());
    }

    #[test]
    fn troca_o_mtime_de_uma_pasta_em_todas_as_plataformas() {
        let root = tempfile::tempdir().expect("tempdir");
        let old = SystemTime::now() - std::time::Duration::from_hours(48);
        set_dir_modified(root.path(), old).expect("envelhecer");
        let got = std::fs::metadata(root.path())
            .expect("meta")
            .modified()
            .expect("mtime");
        assert_eq!(got, old);
    }

    #[cfg(unix)]
    #[test]
    fn modo_e_0700_mesmo_se_o_diretorio_existia_aberto() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path().join("aberto");
        fs::create_dir(&dir).expect("criar");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("chmod");
        ensure_private_dir(&dir).expect("ensure");
        let mode = fs::metadata(&dir).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, updater::constants::UPDATES_DIR_UNIX_MODE);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_e_recusado_como_diretorio_privado() {
        let root = tempfile::tempdir().expect("tempdir");
        let target = root.path().join("alvo");
        std::fs::create_dir(&target).expect("criar alvo");
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let err = ensure_private_dir(&link).expect_err("symlink deve falhar");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }
}
