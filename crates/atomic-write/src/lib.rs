#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Escrita atômica de arquivos compartilhada por Desktop e CLI Web.
//!
//! [`atomic_write`] grava num arquivo temporário vizinho e faz `rename` sobre o destino, mas
//! sem os efeitos colaterais da versão ingênua: o link simbólico é resolvido (o alvo é
//! atualizado, o link continua link), as permissões do arquivo original são copiadas para o
//! temporário e, quando o `rename` não é possível (diretório sem permissão de escrita, destino
//! em mount especial), a gravação cai para escrita direta no próprio arquivo.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Máximo de saltos ao seguir uma cadeia de links simbólicos.
const MAX_SYMLINK_HOPS: usize = 40;

/// Quantidade padrão de novas tentativas de `rename` em [`atomic_write_strict`].
pub const DEFAULT_STRICT_RENAME_RETRIES: usize = 5;

/// Intervalo padrão entre novas tentativas de `rename` em [`atomic_write_strict`].
pub const DEFAULT_STRICT_RENAME_BACKOFF: Duration = Duration::from_millis(25);

/// Permissão Unix privada (`0600`, leitura e escrita só para o dono) aplicada em [`atomic_write_strict`].
pub const PRIVATE_UNIX_MODE: u32 = 0o600;

/// Opções para [`atomic_write_strict_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrictWriteOptions {
    /// Número de novas tentativas de `rename` após a primeira falha (`1 + rename_retries` tentativas
    /// no total).
    pub rename_retries: usize,
    /// Espera entre tentativas consecutivas de `rename`.
    pub rename_backoff: Duration,
    /// Modo Unix imposto ao arquivo temporário e ao destino (ignorado fora de Unix).
    pub unix_mode: u32,
}

impl Default for StrictWriteOptions {
    fn default() -> Self {
        Self {
            rename_retries: DEFAULT_STRICT_RENAME_RETRIES,
            rename_backoff: DEFAULT_STRICT_RENAME_BACKOFF,
            unix_mode: PRIVATE_UNIX_MODE,
        }
    }
}

/// Grava `bytes` em `path` de forma atômica, criando diretórios ausentes.
///
/// - Link simbólico em `path`: o destino final do link é que é substituído.
/// - Arquivo existente: suas permissões são preservadas no novo conteúdo.
/// - Se criar o temporário ou renomear falhar e `path` já for um arquivo comum gravável,
///   o conteúdo é escrito diretamente nele (sem atomicidade, mas sem perder o arquivo).
///
/// Limitação conhecida: o `rename` cria um novo inode, então o dono do arquivo (quando
/// diferente do usuário atual) e hard links existentes não são preservados no caminho atômico.
///
/// # Errors
///
/// Devolve o erro de E/S se nem a gravação atômica nem o fallback direto funcionarem.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = resolve_symlinks(path)?;
    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&parent)?;
    let existing = fs::metadata(&target).ok().filter(fs::Metadata::is_file);
    match write_via_temp(&target, &parent, bytes, existing.as_ref()) {
        Ok(()) => Ok(()),
        Err(err) if existing.is_some() => write_in_place(&target, bytes).map_err(|_| err),
        Err(err) => Err(err),
    }
}

/// Grava `bytes` em `path` de forma estritamente atômica, sem fallback in-place.
///
/// Usa [`StrictWriteOptions::default`]: recusa links simbólicos em `path`, impõe modo `0600` no
/// Unix, tenta o `rename` novamente em caso de falha transitória (p. ex. antivírus ou indexador no
/// Windows) e, se todas as tentativas falharem, remove o temporário e devolve erro sem tocar no
/// arquivo original.
///
/// # Errors
///
/// Devolve `PermissionDenied` se `path` for um link simbólico, ou o erro de E/S da criação do
/// diretório/temporário, sincronização ou `rename` após esgotar as tentativas.
pub fn atomic_write_strict(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write_strict_with(path, bytes, &StrictWriteOptions::default())
}

/// Como [`atomic_write_strict`], com parâmetros configuráveis via [`StrictWriteOptions`].
///
/// # Errors
///
/// Mesmo contrato de [`atomic_write_strict`].
pub fn atomic_write_strict_with(
    path: &Path,
    bytes: &[u8],
    options: &StrictWriteOptions,
) -> io::Result<()> {
    atomic_write_strict_with_renamer(path, bytes, options, |from, to| fs::rename(from, to))
}

fn atomic_write_strict_with_renamer<F>(
    path: &Path,
    bytes: &[u8],
    options: &StrictWriteOptions,
    mut rename_fn: F,
) -> io::Result<()>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "refusing to follow symbolic link",
        ));
    }
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&parent)?;
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let (tmp_path, mut file) = loop {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{file_name}.tmp-{}-{seq}", std::process::id()));
        let mut open = OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(options.unix_mode);
        }
        match open.open(&tmp) {
            Ok(file) => break (tmp, file),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(options.unix_mode))?;
        }
        file.sync_all()?;
        drop(file);
        let mut attempt = 0;
        loop {
            match rename_fn(&tmp_path, path) {
                Ok(()) => break Ok(()),
                Err(_) if attempt < options.rename_retries => {
                    attempt += 1;
                    if !options.rename_backoff.is_zero() {
                        std::thread::sleep(options.rename_backoff);
                    }
                }
                Err(err) => break Err(err),
            }
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result?;
    #[cfg(unix)]
    if let Ok(dir) = File::open(&parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// Segue links simbólicos até o arquivo final; link pendente resolve para o alvo ainda inexistente.
fn resolve_symlinks(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..MAX_SYMLINK_HOPS {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let link = fs::read_link(&current)?;
                current = if link.is_absolute() {
                    link
                } else {
                    current.parent().unwrap_or_else(|| Path::new("")).join(link)
                };
            }
            _ => return Ok(current),
        }
    }
    Err(io::Error::other("too many levels of symbolic links"))
}

fn write_via_temp(
    target: &Path,
    parent: &Path,
    bytes: &[u8],
    existing: Option<&fs::Metadata>,
) -> io::Result<()> {
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let (tmp_path, mut file) = loop {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{file_name}.tmp-{}-{seq}", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // Arquivo novo segue a umask; existente começa restrito até copiarmos o modo.
            options.mode(if existing.is_some() { 0o600 } else { 0o666 });
        }
        match options.open(&tmp) {
            Ok(file) => break (tmp, file),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        if let Some(meta) = existing {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result?;
    // Persiste a entrada de diretório do rename (não existe em Windows; melhor esforço).
    #[cfg(unix)]
    if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}

fn write_in_place(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file: File = OpenOptions::new().write(true).truncate(true).open(target)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "atomic_write_{name}_{}_{}",
                std::process::id(),
                TMP_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
            }
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".tmp-"))
            .collect()
    }

    #[test]
    fn creates_missing_directories_and_file() {
        let s = Scratch::new("create");
        let target = s.0.join("a/b/schema.dbml");
        atomic_write(&target, b"hello").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"hello");
        assert_eq!(leftovers(&s.0.join("a/b")), Vec::<String>::new());
    }

    #[test]
    fn replaces_content() {
        let s = Scratch::new("replace");
        let target = s.0.join("schema.dbml");
        fs::write(&target, "old old old").unwrap();
        atomic_write(&target, b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(leftovers(&s.0), Vec::<String>::new());
    }

    #[cfg(unix)]
    #[test]
    fn keeps_symlink_and_updates_its_target() {
        let s = Scratch::new("symlink");
        let real = s.0.join("real.dbml");
        let link = s.0.join("link.dbml");
        fs::write(&real, "old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        atomic_write(&link, b"new").unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "o link foi trocado por arquivo comum"
        );
        assert_eq!(fs::read(&real).unwrap(), b"new");
    }

    #[cfg(unix)]
    #[test]
    fn follows_relative_and_dangling_symlinks() {
        let s = Scratch::new("relative");
        fs::create_dir_all(s.0.join("sub")).unwrap();
        std::os::unix::fs::symlink("sub/real.dbml", s.0.join("link.dbml")).unwrap();
        atomic_write(&s.0.join("link.dbml"), b"x").unwrap();
        assert_eq!(fs::read(s.0.join("sub/real.dbml")).unwrap(), b"x");
    }

    #[cfg(unix)]
    #[test]
    fn preserves_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let s = Scratch::new("mode");
        let target = s.0.join("run.dbml");
        fs::write(&target, "old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        atomic_write(&target, b"new").unwrap();
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
    }

    #[cfg(unix)]
    #[test]
    fn falls_back_to_in_place_when_directory_is_read_only() {
        use std::os::unix::fs::PermissionsExt;
        let s = Scratch::new("readonly_dir");
        let target = s.0.join("schema.dbml");
        fs::write(&target, "old").unwrap();
        fs::set_permissions(&s.0, fs::Permissions::from_mode(0o555)).unwrap();
        atomic_write(&target, b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
    }

    #[test]
    fn rejects_symlink_loops() {
        #[cfg(unix)]
        {
            let s = Scratch::new("loop");
            let a = s.0.join("a");
            let b = s.0.join("b");
            std::os::unix::fs::symlink(&b, &a).unwrap();
            std::os::unix::fs::symlink(&a, &b).unwrap();
            assert!(atomic_write(&a, b"x").is_err());
        }
    }

    #[test]
    fn strict_write_retries_failing_rename_and_preserves_original_bytes() {
        let s = Scratch::new("strict_fail_rename");
        let target = s.0.join("connections.json");
        let original = b"{\"version\":1,\"connections\":[]}";
        fs::write(&target, original).unwrap();

        let opts = StrictWriteOptions {
            rename_retries: 3,
            rename_backoff: Duration::from_millis(1),
            unix_mode: PRIVATE_UNIX_MODE,
        };
        let mut calls = 0usize;
        let err = atomic_write_strict_with_renamer(&target, b"corrupted?", &opts, |_, _| {
            calls += 1;
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulated locked destination",
            ))
        })
        .unwrap_err();

        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(calls, 1 + opts.rename_retries);
        assert_eq!(fs::read(&target).unwrap(), original);
        assert_eq!(leftovers(&s.0), Vec::<String>::new());
    }

    #[test]
    fn strict_write_succeeds_after_transient_rename_failures() {
        let s = Scratch::new("strict_transient_rename");
        let target = s.0.join("connections.json");
        fs::write(&target, b"old").unwrap();

        let opts = StrictWriteOptions {
            rename_retries: 3,
            rename_backoff: Duration::from_millis(1),
            unix_mode: PRIVATE_UNIX_MODE,
        };
        let mut calls = 0usize;
        atomic_write_strict_with_renamer(&target, b"new-content", &opts, |from, to| {
            calls += 1;
            if calls < 3 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "transient lock",
                ));
            }
            fs::rename(from, to)
        })
        .unwrap();

        assert_eq!(calls, 3);
        assert_eq!(fs::read(&target).unwrap(), b"new-content");
        assert_eq!(leftovers(&s.0), Vec::<String>::new());
    }

    #[cfg(unix)]
    #[test]
    fn strict_write_creates_and_replaces_with_0600_mode() {
        use std::os::unix::fs::PermissionsExt;
        let s = Scratch::new("strict_mode");
        let target = s.0.join("connections.json");
        atomic_write_strict(&target, b"first").unwrap();
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, PRIVATE_UNIX_MODE);

        // Even if the file was loosened to 0644, strict write enforces 0600 on replacement.
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        atomic_write_strict(&target, b"second").unwrap();
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, PRIVATE_UNIX_MODE);
        assert_eq!(fs::read(&target).unwrap(), b"second");
    }

    #[cfg(unix)]
    #[test]
    fn strict_write_rejects_symlinks_without_modifying_target() {
        let s = Scratch::new("strict_symlink");
        let real = s.0.join("real.json");
        let link = s.0.join("link.json");
        fs::write(&real, b"original").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let err = atomic_write_strict(&link, b"overwritten").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&real).unwrap(), b"original");

        // Dangling symlink is also rejected.
        let dangling = s.0.join("dangling.json");
        std::os::unix::fs::symlink(s.0.join("missing.json"), &dangling).unwrap();
        let err = atomic_write_strict(&dangling, b"x").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(!s.0.join("missing.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn strict_write_never_falls_back_to_in_place_in_readonly_dir() {
        use std::os::unix::fs::PermissionsExt;
        let s = Scratch::new("strict_readonly_dir");
        let target = s.0.join("connections.json");
        fs::write(&target, b"original").unwrap();
        fs::set_permissions(&s.0, fs::Permissions::from_mode(0o555)).unwrap();

        let err = atomic_write_strict(&target, b"modified").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&target).unwrap(), b"original");
    }
}
