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
    let raw = match hooks.read_text_file(&canonical)? {
        Some(buf) => buf,
        None => tokio::fs::read_to_string(&canonical)
            .await
            .map_err(|source| AcpError::Io {
                path: canonical.clone(),
                source,
            })?,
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
    let iter = content.lines().skip(skip);
    let collected: Vec<&str> = match limit {
        Some(max) => iter.take(max as usize).collect(),
        None => iter.collect(),
    };
    collected.join("\n")
}
