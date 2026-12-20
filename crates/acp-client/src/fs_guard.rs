//! Workspace-scoped filesystem guardrails for ACP `fs/*` callbacks.

use std::path::{Component, Path, PathBuf};

use crate::constants::{LAYOUT_SIDECAR_SUFFIX, MAX_FS_FILE_BYTES, VERBATIM_PREFIX};
use crate::error::AcpError;

/// Enforces workspace containment and sidecar protection for ACP file requests.
#[derive(Debug, Clone)]
pub struct WorkspaceFsGuard {
    canonical_root: PathBuf,
}

impl WorkspaceFsGuard {
    /// Creates a guard anchored to `workspace_root` after canonicalizing it.
    ///
    /// # Errors
    ///
    /// Returns [`AcpError::InvalidWorkspaceRoot`] if `workspace_root` does not exist
    /// or cannot be canonicalized.
    pub fn new(workspace_root: &Path) -> Result<Self, AcpError> {
        let canonical_root = std::fs::canonicalize(workspace_root).map_err(|source| {
            AcpError::InvalidWorkspaceRoot {
                path: workspace_root.to_path_buf(),
                source,
            }
        })?;
        Ok(Self { canonical_root })
    }

    /// Returns the canonicalized workspace root path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.canonical_root
    }

    /// Resolves and validates `requested` for reading or writing inside the workspace.
    ///
    /// Relative paths are resolved against the canonical workspace root. Existing paths
    /// are canonicalized directly; non-existent paths (for file creation) have their
    /// nearest existing ancestor canonicalized and remaining normal components validated
    /// so `..` traversal or symlink escapes cannot leave the workspace.
    ///
    /// # Errors
    ///
    /// Returns [`AcpError::PathOutsideWorkspace`] if the resolved path escapes the
    /// workspace root, or [`AcpError::ForbiddenSidecarAccess`] if it targets a
    /// `.layout.json` sidecar file.
    pub fn resolve_path(&self, requested: &Path) -> Result<PathBuf, AcpError> {
        let candidate = if requested.is_absolute() {
            requested.to_path_buf()
        } else {
            self.canonical_root.join(requested)
        };

        let resolved =
            canonicalize_with_nonexistent_tail(&candidate).map_err(|source| AcpError::Io {
                path: candidate.clone(),
                source,
            })?;

        if !resolved.starts_with(&self.canonical_root) {
            return Err(AcpError::PathOutsideWorkspace {
                path: requested.to_path_buf(),
            });
        }

        if is_layout_sidecar(&resolved) {
            return Err(AcpError::ForbiddenSidecarAccess {
                path: requested.to_path_buf(),
            });
        }

        Ok(resolved)
    }

    /// Validates that a payload size does not exceed [`MAX_FS_FILE_BYTES`].
    ///
    /// # Errors
    ///
    /// Returns [`AcpError::FileTooLarge`] when `len > MAX_FS_FILE_BYTES`.
    pub fn check_size(&self, path: &Path, len: usize) -> Result<(), AcpError> {
        if len > MAX_FS_FILE_BYTES {
            return Err(AcpError::FileTooLarge {
                path: path.to_path_buf(),
                max_bytes: MAX_FS_FILE_BYTES,
            });
        }
        Ok(())
    }
}

/// Returns `true` if `path` ends with the protected `.layout.json` sidecar suffix.
#[must_use]
pub fn is_layout_sidecar(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(LAYOUT_SIDECAR_SUFFIX))
}

/// Forma do caminho que o sistema aceita como diretório atual: tira o prefixo `\\?\` de
/// `\\?\C:\...`, que o `cmd.exe` recusa. `\\?\UNC\...` e caminhos Unix ficam como estão.
/// Só para mostrar ao agente; o [`WorkspaceFsGuard`] continua comparando caminhos canônicos.
#[must_use]
pub fn display_path(path: &Path) -> PathBuf {
    let Some(rest) = path
        .to_str()
        .and_then(|text| text.strip_prefix(VERBATIM_PREFIX))
    else {
        return path.to_path_buf();
    };
    let mut chars = rest.chars();
    let is_drive = matches!(
        (chars.next(), chars.next()),
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic()
    );
    if is_drive {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn canonicalize_with_nonexistent_tail(path: &Path) -> std::io::Result<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut tail = Vec::new();

    // `symlink_metadata` does not follow links: `exists()` would call a dangling link "new"
    // and a later write would create its target, possibly outside the workspace.
    while std::fs::symlink_metadata(&existing).is_err() {
        let Some(file_name) = existing.file_name() else {
            break;
        };
        tail.push(file_name.to_os_string());
        if !existing.pop() {
            break;
        }
    }

    let mut resolved = std::fs::canonicalize(&existing).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            // `existing` is on disk, so only a dangling symlink gets here: refuse it.
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "dangling symlink")
        } else {
            err
        }
    })?;
    for segment in tail.into_iter().rev() {
        let seg_path = Path::new(&segment);
        for comp in seg_path.components() {
            match comp {
                Component::Normal(part) => resolved.push(part),
                Component::CurDir => {}
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "unexpected root component in path tail",
                    ));
                }
            }
        }
    }

    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn allows_valid_dbml_inside_workspace() {
        let dir = tempdir().unwrap();
        let dbml = dir.path().join("schema.dbml");
        std::fs::write(&dbml, "Table users { id int [pk] }\n").unwrap();

        let guard = WorkspaceFsGuard::new(dir.path()).unwrap();
        let resolved = guard.resolve_path(Path::new("schema.dbml")).unwrap();
        assert_eq!(resolved, std::fs::canonicalize(&dbml).unwrap());
    }

    #[test]
    fn allows_new_dbml_file_inside_workspace() {
        let dir = tempdir().unwrap();
        let guard = WorkspaceFsGuard::new(dir.path()).unwrap();
        let resolved = guard
            .resolve_path(Path::new("sub/new_schema.dbml"))
            .unwrap();
        assert!(resolved.starts_with(guard.root()));
        assert!(resolved.ends_with("sub/new_schema.dbml"));
    }

    #[test]
    fn rejects_parent_directory_traversal() {
        let dir = tempdir().unwrap();
        let guard = WorkspaceFsGuard::new(dir.path()).unwrap();
        let err = guard
            .resolve_path(Path::new("../outside.dbml"))
            .unwrap_err();
        assert!(matches!(err, AcpError::PathOutsideWorkspace { .. }));
    }

    #[test]
    fn rejects_layout_sidecar_access() {
        let dir = tempdir().unwrap();
        let guard = WorkspaceFsGuard::new(dir.path()).unwrap();
        let err = guard
            .resolve_path(Path::new("schema.dbml.layout.json"))
            .unwrap_err();
        assert!(matches!(err, AcpError::ForbiddenSidecarAccess { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escaping_workspace() {
        use std::os::unix::fs::symlink;

        let workspace = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let secret = outside.path().join("secret.dbml");
        std::fs::write(&secret, "Table secret { id int }").unwrap();

        let link = workspace.path().join("escape.dbml");
        symlink(&secret, &link).unwrap();

        let guard = WorkspaceFsGuard::new(workspace.path()).unwrap();
        let err = guard.resolve_path(&link).unwrap_err();
        assert!(matches!(err, AcpError::PathOutsideWorkspace { .. }));
    }

    #[test]
    fn rejects_dangling_symlink_to_outside_workspace() {
        let workspace = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let link = workspace.path().join("x.dbml");
        // Target does not exist: `exists()` would follow the link and call it a new file.
        if !try_symlink(&outside.path().join("novo.dbml"), &link) {
            return; // Windows without symlink privilege.
        }

        let guard = WorkspaceFsGuard::new(workspace.path()).unwrap();
        assert!(guard.resolve_path(Path::new("x.dbml")).is_err());
    }

    fn try_symlink(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        let res = std::os::unix::fs::symlink(target, link);
        #[cfg(windows)]
        let res = std::os::windows::fs::symlink_file(target, link);
        res.is_ok()
    }

    #[test]
    fn display_path_drops_verbatim_prefix_of_drive_paths() {
        assert_eq!(display_path(Path::new(r"\\?\C:\x")), PathBuf::from(r"C:\x"));
        assert_eq!(
            display_path(Path::new(r"\\?\d:\projetos\db")),
            PathBuf::from(r"d:\projetos\db")
        );
    }

    #[test]
    fn display_path_keeps_unc_and_plain_paths() {
        for kept in [r"\\?\UNC\server\share\x", "/home/u/db", r"C:\x", ""] {
            assert_eq!(display_path(Path::new(kept)), PathBuf::from(kept));
        }
    }

    #[test]
    fn rejects_oversized_file() {
        let dir = tempdir().unwrap();
        let guard = WorkspaceFsGuard::new(dir.path()).unwrap();
        let err = guard
            .check_size(Path::new("big.dbml"), MAX_FS_FILE_BYTES + 1)
            .unwrap_err();
        assert!(matches!(err, AcpError::FileTooLarge { .. }));
    }
}
