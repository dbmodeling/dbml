//! Desktop Saved Connections controller: serial op queue, reliable undo, echo suppression,
//! document origin tracking, and weak-TLS confirmation state (tickets 14, 20, 21, 22).
//!
//! Consumed by the Desktop Connections panel and Connect dialog (Onda 4: tickets 06 & 07).

#![allow(dead_code, unused_imports)]

pub mod panel_vm;
mod queue;
mod state;
#[cfg(test)]
mod tests;
pub mod weak_tls;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use db_introspect::saved::{
    ConnectionGroup, ConnectionId, GroupId, Op, SavedConnection, SecretStore,
};
use zeroize::Zeroizing;

pub use panel_vm::{
    LastUnsavedConnection, PanelListing, PanelToast, PanelToastKind, ResolvedSecret,
    VisibleGroupSection, build_panel_listing, connect_picker_detail, format_secondary_line,
    generate_uuid_v4, masked_connection_url, matches_connect_picker, new_connection_id, new_group,
    resolve_saved_password, reveal_file_command, reveal_file_in_os, should_route_undo_to_panel,
};
pub use queue::{OpEvent, OpQueue, SecretAction, WakeCallback, sha256_bytes};
pub use state::{ConflictNotice, DocumentOrigin, OriginStatus, SavedConnectionsState};
pub use weak_tls::{WeakTlsAckTracker, is_remote_connection, is_weak_tls, needs_weak_tls_warning};

/// Error returned by [`SavedConnectionsController::wait_for_generation`] when the worker does not
/// reach the requested generation within the timeout budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitError {
    /// Timeout elapsed before the target generation was applied.
    Timeout {
        /// Target generation that was not reached in time.
        target: u64,
    },
    /// The worker thread terminated before producing the target generation.
    Disconnected {
        /// Target generation that was not reached.
        target: u64,
    },
}

impl fmt::Display for WaitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout { target } => {
                write!(
                    f,
                    "timed out waiting for saved connections generation {target}"
                )
            }
            Self::Disconnected { target } => {
                write!(
                    f,
                    "saved connections worker disconnected before generation {target}"
                )
            }
        }
    }
}

impl std::error::Error for WaitError {}

/// Coordinates the serial [`OpQueue`] worker with the UI-preserving [`SavedConnectionsState`].
pub struct SavedConnectionsController {
    path: PathBuf,
    secret_store: Arc<dyn SecretStore>,
    queue: OpQueue,
    state: SavedConnectionsState,
}

impl SavedConnectionsController {
    /// Creates a new controller backed by `path` (`connections.json`) and `secret_store`.
    ///
    /// # Errors
    ///
    /// Returns [`io::Error`] if the serial worker thread cannot be spawned.
    pub fn new(path: PathBuf, secret_store: Arc<dyn SecretStore>) -> io::Result<Self> {
        Self::with_notifier(path, secret_store, None)
    }

    /// Like [`Self::new`], with an optional wake callback invoked whenever an [`OpEvent`] is ready.
    ///
    /// # Errors
    ///
    /// Returns [`io::Error`] if the serial worker thread cannot be spawned.
    pub fn with_notifier(
        path: PathBuf,
        secret_store: Arc<dyn SecretStore>,
        on_event: Option<WakeCallback>,
    ) -> io::Result<Self> {
        let queue = OpQueue::new(path.clone(), Arc::clone(&secret_store), on_event)?;
        Ok(Self {
            path,
            secret_store,
            queue,
            state: SavedConnectionsState::new(),
        })
    }

    /// Returns the path of `connections.json` managed by this controller.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns a cloned handle to the backing [`SecretStore`] for background password lookups.
    #[must_use]
    pub fn secret_store(&self) -> Arc<dyn SecretStore> {
        Arc::clone(&self.secret_store)
    }

    /// Returns an immutable reference to the current UI/model state.
    #[must_use]
    pub const fn state(&self) -> &SavedConnectionsState {
        &self.state
    }

    /// Returns a mutable reference to the current UI/model state (for selection, rename draft,
    /// search query, weak-TLS ack, and document origin updates).
    pub const fn state_mut(&mut self) -> &mut SavedConnectionsState {
        &mut self.state
    }

    /// Drains all ready events from the serial worker and applies them in order to [`Self::state`].
    pub fn drain_events(&mut self) -> Vec<OpEvent> {
        let events = self.queue.drain_ready();
        for event in &events {
            let _ = self.state.apply_event(event);
        }
        events
    }

    /// Blocks until `state.applied_generation >= target_generation` or `timeout` elapses,
    /// applying every received event in order and returning them.
    ///
    /// # Errors
    ///
    /// Returns [`WaitError::Timeout`] if `timeout` elapses first or [`WaitError::Disconnected`] if
    /// the worker shuts down unexpectedly.
    pub fn wait_for_generation(
        &mut self,
        target_generation: u64,
        timeout: Duration,
    ) -> Result<Vec<OpEvent>, WaitError> {
        let mut collected = self.drain_events();
        let deadline = Instant::now() + timeout;
        while self.state.applied_generation < target_generation {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(WaitError::Timeout {
                    target: target_generation,
                });
            }
            match self.queue.recv_timeout(remaining) {
                Ok(event) => {
                    let _ = self.state.apply_event(&event);
                    collected.push(event);
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(WaitError::Timeout {
                        target: target_generation,
                    });
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(WaitError::Disconnected {
                        target: target_generation,
                    });
                }
            }
        }
        Ok(collected)
    }

    /// Enqueues a raw [`Op`] with an explicit [`SecretAction`].
    pub fn enqueue_op(&mut self, op: Op, secret_action: SecretAction) -> u64 {
        self.queue.enqueue_op(op, secret_action)
    }

    /// Enqueues adding a new connection, optionally saving a target-bound password first.
    pub fn add_connection(
        &mut self,
        mut connection: SavedConnection,
        password: Option<Zeroizing<String>>,
    ) -> u64 {
        let secret_action = match password {
            Some(pw) => {
                connection.password_saved = true;
                SecretAction::Save { password: pw }
            }
            None => SecretAction::None,
        };
        self.queue
            .enqueue_op(Op::AddConnection { connection }, secret_action)
    }

    /// Enqueues updating an existing connection, enforcing target-bound password invalidation
    /// (ticket 12) and ticket 22 secret/file ordering.
    pub fn update_connection(
        &mut self,
        previous: &SavedConnection,
        mut updated: SavedConnection,
        new_password: Option<Zeroizing<String>>,
    ) -> u64 {
        let new_pw_provided = new_password.is_some();
        if new_pw_provided {
            updated.password_saved = true;
        }
        let plan = Op::update_connection(previous, updated, new_pw_provided);
        let secret_action = if let Some(pw) = new_password {
            SecretAction::Save { password: pw }
        } else if plan.clear_saved_secret
            || (previous.password_saved
                && matches!(&plan.op, Op::UpdateConnection { connection, .. } if !connection.password_saved))
        {
            SecretAction::ClearAfterCommit {
                id: previous.id.clone(),
            }
        } else {
            SecretAction::None
        };
        self.queue.enqueue_op(plan.op, secret_action)
    }

    /// Enqueues renaming a connection at `expected_rev`.
    pub fn rename_connection(
        &mut self,
        id: ConnectionId,
        name: impl Into<String>,
        expected_rev: u64,
    ) -> u64 {
        self.queue.enqueue_op(
            Op::Rename {
                id,
                name: name.into(),
                expected_rev,
            },
            SecretAction::None,
        )
    }

    /// Enqueues moving a connection to `group` (or `None` for ungrouped) at `expected_rev`.
    pub fn move_to_group(
        &mut self,
        id: ConnectionId,
        group: Option<GroupId>,
        expected_rev: u64,
    ) -> u64 {
        self.queue.enqueue_op(
            Op::MoveToGroup {
                id,
                group,
                expected_rev,
            },
            SecretAction::None,
        )
    }

    /// Enqueues duplicating an existing connection under `new_id`.
    pub fn duplicate_connection(
        &mut self,
        id: ConnectionId,
        new_id: ConnectionId,
        new_name: Option<String>,
    ) -> u64 {
        self.queue.enqueue_op(
            Op::Duplicate {
                id,
                new_id,
                new_name,
            },
            SecretAction::None,
        )
    }

    /// Enqueues removing a connection at `expected_rev` (commits first, then deletes any saved
    /// secret while keeping it in RAM for undo).
    pub fn remove_connection(&mut self, id: ConnectionId, expected_rev: u64) -> u64 {
        self.queue.enqueue_op(
            Op::RemoveConnection { id, expected_rev },
            SecretAction::None,
        )
    }

    /// Enqueues creating a new connection group.
    pub fn add_group(&mut self, group: ConnectionGroup) -> u64 {
        self.queue
            .enqueue_op(Op::add_group(group), SecretAction::None)
    }

    /// Enqueues renaming a connection group at `expected_rev`.
    pub fn rename_group(&mut self, id: GroupId, name: impl Into<String>, expected_rev: u64) -> u64 {
        self.queue.enqueue_op(
            Op::RenameGroup {
                id,
                name: name.into(),
                expected_rev,
            },
            SecretAction::None,
        )
    }

    /// Enqueues removing a connection group at `expected_rev`.
    pub fn remove_group(&mut self, id: GroupId, expected_rev: u64) -> u64 {
        self.queue
            .enqueue_op(Op::RemoveGroup { id, expected_rev }, SecretAction::None)
    }

    /// Enqueues toggling a group's collapsed state at `expected_rev`.
    pub fn set_collapsed(&mut self, id: GroupId, collapsed: bool, expected_rev: u64) -> u64 {
        self.queue.enqueue_op(
            Op::SetCollapsed {
                id,
                collapsed,
                expected_rev,
            },
            SecretAction::None,
        )
    }

    /// Enqueues an undo operation into the same serial FIFO queue.
    pub fn undo(&mut self) -> u64 {
        self.queue.enqueue_undo()
    }

    /// Enqueues a reload from disk (from file watcher or window focus) into the same FIFO queue.
    pub fn reload(&mut self) -> u64 {
        self.queue.enqueue_reload()
    }
}
