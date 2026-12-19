//! Workspace file callbacks (`fs/read_text_file`, `fs/write_text_file`) guarded by
//! [`WorkspaceFsGuard`].

use agent_client_protocol::v1::schema::{ReadTextFileRequest, WriteTextFileRequest};

use super::WorkspaceFileHooks;
use crate::error::AcpError;
use crate::fs_guard::WorkspaceFsGuard;

pub(super) async fn handle_read_text_file(
    guard: &WorkspaceFsGuard,
    hooks: &dyn WorkspaceFileHooks,
    request: &ReadTextFileRequest,
) -> Result<String, AcpError> {
    let canonical = guard.resolve_path(&request.path)?;
    let raw = if let Some(buf) = hooks.read_text_file(&canonical)? {
        buf
    } else {
        let io_err = |source| AcpError::Io {
            path: canonical.clone(),
            source,
        };
        // Size first: a multi-GB file must not be loaded just to be refused.
        let len = tokio::fs::metadata(&canonical).await.map_err(io_err)?.len();
        guard.check_size(&canonical, usize::try_from(len).unwrap_or(usize::MAX))?;
        tokio::fs::read_to_string(&canonical)
            .await
            .map_err(io_err)?
    };
    guard.check_size(&canonical, raw.len())?;
    Ok(slice_lines(&raw, request.line, request.limit))
}

pub(super) async fn handle_write_text_file(
    guard: &WorkspaceFsGuard,
    hooks: &dyn WorkspaceFileHooks,
    request: &WriteTextFileRequest,
) -> Result<(), AcpError> {
    let canonical = guard.resolve_path(&request.path)?;
    guard.check_size(&canonical, request.content.len())?;

    if hooks.write_text_file(&canonical, &request.content)? {
        return Ok(());
    }

    if let Some(parent) = canonical.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| AcpError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
    }

    tokio::fs::write(&canonical, &request.content)
        .await
        .map_err(|source| AcpError::Io {
            path: canonical,
            source,
        })
}

pub(super) fn slice_lines(content: &str, start_line: Option<u32>, limit: Option<u32>) -> String {
    if start_line.is_none() && limit.is_none() {
        return content.to_owned();
    }
    let skip = start_line.unwrap_or(1).saturating_sub(1) as usize;
    // `split_inclusive` keeps each line's own `\r\n`/`\n`, so a rewritten slice stays consistent.
    let iter = content.split_inclusive('\n').skip(skip);
    match limit {
        Some(max) => iter.take(max as usize).collect(),
        None => iter.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::MAX_FS_FILE_BYTES;
    use agent_client_protocol::v1::schema::ReadTextFileRequest;
    use tempfile::tempdir;

    struct NoHooks;
    impl WorkspaceFileHooks for NoHooks {}

    async fn read(dir: &std::path::Path, name: &str) -> Result<String, AcpError> {
        let guard = WorkspaceFsGuard::new(dir).unwrap();
        handle_read_text_file(&guard, &NoHooks, &ReadTextFileRequest::new("s", name)).await
    }

    #[tokio::test]
    async fn oversized_file_is_refused_before_reading() {
        let dir = tempdir().unwrap();
        // Invalid UTF-8: reading it would fail with `Io`, not `FileTooLarge`.
        std::fs::write(
            dir.path().join("big.dbml"),
            vec![0xFF; MAX_FS_FILE_BYTES + 1],
        )
        .unwrap();
        let err = read(dir.path(), "big.dbml").await.unwrap_err();
        assert!(matches!(err, AcpError::FileTooLarge { .. }), "{err:?}");
    }

    #[test]
    fn partial_read_keeps_crlf() {
        assert_eq!(
            slice_lines("a\r\nb\r\nc\r\nd\r\n", Some(2), Some(2)),
            "b\r\nc\r\n"
        );
        assert_eq!(slice_lines("a\r\nb", Some(2), None), "b");
    }

    #[tokio::test]
    async fn missing_file_is_a_not_found_io_error() {
        let dir = tempdir().unwrap();
        let err = read(dir.path(), "nope.dbml").await.unwrap_err();
        assert!(
            matches!(&err, AcpError::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound),
            "{err:?}"
        );
    }
}
