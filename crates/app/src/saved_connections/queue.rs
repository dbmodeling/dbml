//! Serial FIFO worker queue, reliable undo stack, and SHA-256 echo suppression (tickets 20 & 22).

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use db_introspect::saved::store;
use db_introspect::saved::{
    Applied, ConnectionId, Op, SavedConnections, SecretStore, get_bound, set_bound,
    target_bind_hash,
};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::constants::{SAVED_CONNECTIONS_UNDO_LIMIT, SAVED_CONNECTIONS_WORKER_NAME};

/// Length of a SHA-256 digest in bytes.
const SHA256_BYTES: usize = 32;

/// Optional secret-store action paired with a persisted [`Op`], following ticket 22 ordering.
#[derive(Debug, Clone)]
pub enum SecretAction {
    /// No explicit secret write/clear; `Op::RemoveConnection` still deletes any saved password
    /// after commit and keeps it in RAM for undo.
    None,
    /// Save (or replace) a target-bound password in [`SecretStore`] **before** committing `op`,
    /// rolling back if `commit` fails or returns `Noop`/`Conflict`.
    Save {
        /// Plaintext password held in zeroizing memory until written to the secret store.
        password: Zeroizing<String>,
    },
    /// Delete the saved password for `id` **after** `commit` succeeds (preserving it in RAM for
    /// undo when possible).
    ClearAfterCommit {
        /// Connection identifier whose secret should be cleared.
        id: ConnectionId,
    },
}

/// Result emitted by the serial worker for each enqueued task.
#[derive(Debug, Clone)]
pub enum OpEvent {
    /// A mutation or reload produced a fresh [`SavedConnections`] snapshot.
    StateUpdated {
        /// Monotonic generation assigned when the task was enqueued.
        generation: u64,
        /// Updated state loaded from or committed to disk.
        state: SavedConnections,
        /// Current depth of the worker's undo stack.
        undo_len: usize,
        /// `true` when produced by a `Reload` task rather than a local write.
        from_reload: bool,
    },
    /// A `Reload` observed bytes whose SHA-256 matched the last self-written JSON.
    EchoIgnored {
        /// Monotonic generation assigned when the reload was enqueued.
        generation: u64,
        /// Current depth of the worker's undo stack.
        undo_len: usize,
    },
    /// A mutation or undo encountered an optimistic-concurrency `rev` mismatch.
    Conflict {
        /// Monotonic generation assigned when the task was enqueued.
        generation: u64,
        /// Latest state from disk (not overwritten by the stale op).
        latest: SavedConnections,
        /// Current depth of the worker's undo stack.
        undo_len: usize,
    },
    /// A mutation or undo was a no-op (for example empty undo stack or missing target id).
    Noop {
        /// Monotonic generation assigned when the task was enqueued.
        generation: u64,
        /// Current depth of the worker's undo stack.
        undo_len: usize,
    },
    /// Store or secret-store operation failed.
    Error {
        /// Monotonic generation assigned when the task was enqueued.
        generation: u64,
        /// Sanitized error message (never contains passwords).
        message: String,
        /// Current depth of the worker's undo stack.
        undo_len: usize,
    },
}

impl OpEvent {
    /// Returns the monotonic generation assigned to this event.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        match self {
            Self::StateUpdated { generation, .. }
            | Self::EchoIgnored { generation, .. }
            | Self::Conflict { generation, .. }
            | Self::Noop { generation, .. }
            | Self::Error { generation, .. } => *generation,
        }
    }
}

enum TaskKind {
    Apply {
        op: Box<Op>,
        secret_action: SecretAction,
    },
    Undo,
    Reload,
}

struct QueuedTask {
    generation: u64,
    kind: TaskKind,
}

struct UndoEntry {
    inverse: Op,
    /// Password retained only in RAM so undoing a delete/clear restores the bound secret.
    restore_secret: Option<Zeroizing<String>>,
}

/// Optional callback invoked on the worker thread right after pushing an [`OpEvent`].
pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;

/// Single-threaded FIFO queue executing all `connections.json` and keychain operations in order.
pub struct OpQueue {
    tx: Option<Sender<QueuedTask>>,
    rx: Receiver<OpEvent>,
    next_generation: u64,
    worker: Option<JoinHandle<()>>,
}

impl OpQueue {
    /// Spawns the serial worker thread operating on `path` and `secret_store`.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if the OS refuses to spawn the worker thread.
    pub fn new(
        path: PathBuf,
        secret_store: Arc<dyn SecretStore>,
        on_event: Option<WakeCallback>,
    ) -> io::Result<Self> {
        let (task_tx, task_rx) = mpsc::channel::<QueuedTask>();
        let (event_tx, event_rx) = mpsc::channel::<OpEvent>();

        let mut worker_state = Worker::new(path, secret_store, event_tx, on_event);
        let handle = thread::Builder::new()
            .name(SAVED_CONNECTIONS_WORKER_NAME.to_owned())
            .spawn(move || worker_state.run(&task_rx))?;

        Ok(Self {
            tx: Some(task_tx),
            rx: event_rx,
            next_generation: 0,
            worker: Some(handle),
        })
    }

    /// Enqueues a persisted [`Op`] with an optional [`SecretAction`], returning its generation.
    pub fn enqueue_op(&mut self, op: Op, secret_action: SecretAction) -> u64 {
        self.enqueue(TaskKind::Apply {
            op: Box::new(op),
            secret_action,
        })
    }

    /// Enqueues an `Undo` task into the same FIFO queue, returning its generation.
    ///
    /// The top undo entry is popped **only when this task executes** on the worker thread.
    pub fn enqueue_undo(&mut self) -> u64 {
        self.enqueue(TaskKind::Undo)
    }

    /// Enqueues a `Reload` task (from file watcher or window focus), returning its generation.
    pub fn enqueue_reload(&mut self) -> u64 {
        self.enqueue(TaskKind::Reload)
    }

    /// Non-blockingly drains all currently available [`OpEvent`]s from the worker.
    pub fn drain_ready(&self) -> Vec<OpEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            events.push(event);
        }
        events
    }

    /// Receives the next [`OpEvent`], blocking up to `timeout`.
    ///
    /// # Errors
    ///
    /// Returns [`RecvTimeoutError`] if `timeout` elapses or the worker disconnected.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<OpEvent, RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }

    fn enqueue(&mut self, kind: TaskKind) -> u64 {
        self.next_generation = self.next_generation.saturating_add(1);
        let generation = self.next_generation;
        if let Some(tx) = &self.tx {
            let _ = tx.send(QueuedTask { generation, kind });
        }
        generation
    }
}

impl Drop for OpQueue {
    fn drop(&mut self) {
        // Close channel first so the worker loop terminates cleanly.
        drop(self.tx.take());
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct Worker {
    path: PathBuf,
    secret_store: Arc<dyn SecretStore>,
    event_tx: Sender<OpEvent>,
    on_event: Option<WakeCallback>,
    undo_stack: VecDeque<UndoEntry>,
    last_written_hash: Option<[u8; SHA256_BYTES]>,
}

impl Worker {
    fn new(
        path: PathBuf,
        secret_store: Arc<dyn SecretStore>,
        event_tx: Sender<OpEvent>,
        on_event: Option<WakeCallback>,
    ) -> Self {
        Self {
            path,
            secret_store,
            event_tx,
            on_event,
            undo_stack: VecDeque::with_capacity(SAVED_CONNECTIONS_UNDO_LIMIT),
            last_written_hash: None,
        }
    }

    fn run(&mut self, task_rx: &Receiver<QueuedTask>) {
        while let Ok(task) = task_rx.recv() {
            let event = match task.kind {
                TaskKind::Apply { op, secret_action } => {
                    self.handle_apply(task.generation, &op, secret_action)
                }
                TaskKind::Undo => self.handle_undo(task.generation),
                TaskKind::Reload => self.handle_reload(task.generation),
            };
            let _ = self.event_tx.send(event);
            if let Some(cb) = &self.on_event {
                cb();
            }
        }
    }

    fn push_undo(&mut self, entry: UndoEntry) {
        if self.undo_stack.len() >= SAVED_CONNECTIONS_UNDO_LIMIT {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(entry);
    }

    fn record_self_write(&mut self, state: &SavedConnections) {
        if let Ok(json) = state.to_json() {
            self.last_written_hash = Some(sha256_bytes(json.as_bytes()));
        }
    }

    fn handle_apply(
        &mut self,
        generation: u64,
        op: &Op,
        secret_action: SecretAction,
    ) -> OpEvent {
        match secret_action {
            SecretAction::Save { password } => {
                self.handle_apply_with_save(generation, op, &password)
            }
            SecretAction::ClearAfterCommit { id } => {
                self.handle_apply_with_clear(generation, op, &id)
            }
            SecretAction::None => self.handle_apply_plain(generation, op),
        }
    }

    fn handle_apply_plain(&mut self, generation: u64, op: &Op) -> OpEvent {
        match store::commit(&self.path, op) {
            Ok((next, Applied::Applied { inverse })) => {
                self.record_self_write(&next);
                let restore_secret = self.delete_secret_if_connection_removed(&inverse);
                self.push_undo(UndoEntry {
                    inverse: *inverse,
                    restore_secret,
                });
                OpEvent::StateUpdated {
                    generation,
                    state: next,
                    undo_len: self.undo_stack.len(),
                    from_reload: false,
                }
            }
            Ok((latest, Applied::Conflict)) => OpEvent::Conflict {
                generation,
                latest,
                undo_len: self.undo_stack.len(),
            },
            Ok((_, Applied::Noop)) => OpEvent::Noop {
                generation,
                undo_len: self.undo_stack.len(),
            },
            Err(err) => OpEvent::Error {
                generation,
                message: err.to_string(),
                undo_len: self.undo_stack.len(),
            },
        }
    }

    fn handle_apply_with_save(
        &mut self,
        generation: u64,
        op: &Op,
        password: &Zeroizing<String>,
    ) -> OpEvent {
        let Some(target_conn) = op_target_connection(op) else {
            return self.handle_apply_plain(generation, op);
        };
        let id = target_conn.id.as_str();
        let bind = target_bind_hash(target_conn);

        // Snapshot any previous raw secret envelope so rollback on commit failure/conflict or undo
        // can restore it cleanly.
        let prev_raw_secret = if matches!(op, Op::UpdateConnection { .. }) {
            self.secret_store.get(id).ok().flatten()
        } else {
            None
        };

        // Ticket 22: write secret FIRST (off file lock).
        if let Err(err) = set_bound(&*self.secret_store, id, password, &bind) {
            return OpEvent::Error {
                generation,
                message: err.to_string(),
                undo_len: self.undo_stack.len(),
            };
        }

        // Ticket 22: then commit `connections.json`. Roll back secret on error, Noop, or Conflict.
        match store::commit(&self.path, op) {
            Ok((next, Applied::Applied { inverse })) => {
                self.record_self_write(&next);
                let restore_secret =
                    extract_previous_password(&inverse, prev_raw_secret.as_deref().map(String::as_str));
                self.push_undo(UndoEntry {
                    inverse: *inverse,
                    restore_secret,
                });
                OpEvent::StateUpdated {
                    generation,
                    state: next,
                    undo_len: self.undo_stack.len(),
                    from_reload: false,
                }
            }
            Ok((latest, Applied::Conflict)) => {
                self.rollback_secret(id, prev_raw_secret.as_deref().map(String::as_str));
                OpEvent::Conflict {
                    generation,
                    latest,
                    undo_len: self.undo_stack.len(),
                }
            }
            Ok((_, Applied::Noop)) => {
                self.rollback_secret(id, prev_raw_secret.as_deref().map(String::as_str));
                OpEvent::Noop {
                    generation,
                    undo_len: self.undo_stack.len(),
                }
            }
            Err(err) => {
                self.rollback_secret(id, prev_raw_secret.as_deref().map(String::as_str));
                OpEvent::Error {
                    generation,
                    message: err.to_string(),
                    undo_len: self.undo_stack.len(),
                }
            }
        }
    }

    fn handle_apply_with_clear(
        &mut self,
        generation: u64,
        op: &Op,
        id: &ConnectionId,
    ) -> OpEvent {
        // Ticket 22: commit FIRST, then delete from secret store.
        match store::commit(&self.path, op) {
            Ok((next, Applied::Applied { inverse })) => {
                self.record_self_write(&next);
                let restore_secret = match &*inverse {
                    Op::UpdateConnection { connection: prev, .. } if prev.password_saved => {
                        let bind = target_bind_hash(prev);
                        get_bound(&*self.secret_store, id.as_str(), &bind)
                            .ok()
                            .flatten()
                    }
                    _ => None,
                };
                let _ = self.secret_store.delete(id.as_str());
                self.push_undo(UndoEntry {
                    inverse: *inverse,
                    restore_secret,
                });
                OpEvent::StateUpdated {
                    generation,
                    state: next,
                    undo_len: self.undo_stack.len(),
                    from_reload: false,
                }
            }
            Ok((latest, Applied::Conflict)) => OpEvent::Conflict {
                generation,
                latest,
                undo_len: self.undo_stack.len(),
            },
            Ok((_, Applied::Noop)) => OpEvent::Noop {
                generation,
                undo_len: self.undo_stack.len(),
            },
            Err(err) => OpEvent::Error {
                generation,
                message: err.to_string(),
                undo_len: self.undo_stack.len(),
            },
        }
    }

    fn handle_undo(&mut self, generation: u64) -> OpEvent {
        let Some(entry) = self.undo_stack.pop_back() else {
            return OpEvent::Noop {
                generation,
                undo_len: 0,
            };
        };

        // If undoing a delete or password-clearing update, restore the bound secret FIRST
        // (ticket 22) and roll back on commit failure/conflict.
        let restored_id = if let Some(pw) = &entry.restore_secret
            && let Some(conn) = op_target_connection(&entry.inverse)
            && conn.password_saved
        {
            let id = conn.id.as_str();
            let bind = target_bind_hash(conn);
            if let Err(err) = set_bound(&*self.secret_store, id, pw, &bind) {
                return OpEvent::Error {
                    generation,
                    message: err.to_string(),
                    undo_len: self.undo_stack.len(),
                };
            }
            Some(conn.id.clone())
        } else {
            None
        };

        match store::commit(&self.path, &entry.inverse) {
            Ok((next, Applied::Applied { inverse })) => {
                self.record_self_write(&next);
                // If undo removed a previously added connection that had a saved password, clean up
                // its keychain entry after commit.
                if matches!(entry.inverse, Op::RemoveConnection { .. }) {
                    let _ = self.delete_secret_if_connection_removed(&inverse);
                }
                OpEvent::StateUpdated {
                    generation,
                    state: next,
                    undo_len: self.undo_stack.len(),
                    from_reload: false,
                }
            }
            Ok((latest, Applied::Conflict)) => {
                if let Some(id) = restored_id {
                    let _ = self.secret_store.delete(id.as_str());
                }
                OpEvent::Conflict {
                    generation,
                    latest,
                    undo_len: self.undo_stack.len(),
                }
            }
            Ok((_, Applied::Noop)) => {
                if let Some(id) = restored_id {
                    let _ = self.secret_store.delete(id.as_str());
                }
                OpEvent::Noop {
                    generation,
                    undo_len: self.undo_stack.len(),
                }
            }
            Err(err) => {
                if let Some(id) = restored_id {
                    let _ = self.secret_store.delete(id.as_str());
                }
                OpEvent::Error {
                    generation,
                    message: err.to_string(),
                    undo_len: self.undo_stack.len(),
                }
            }
        }
    }

    fn handle_reload(&mut self, generation: u64) -> OpEvent {
        if let Some(last_hash) = self.last_written_hash
            && let Ok(bytes) = fs::read(&self.path)
            && sha256_bytes(&bytes) == last_hash
        {
            return OpEvent::EchoIgnored {
                generation,
                undo_len: self.undo_stack.len(),
            };
        }

        // External change (or initial load): clear self-write hash so a future revert to old
        // bytes is not misclassified as an echo.
        self.last_written_hash = None;

        match store::load(&self.path) {
            Ok(state) => OpEvent::StateUpdated {
                generation,
                state,
                undo_len: self.undo_stack.len(),
                from_reload: true,
            },
            Err(err) => OpEvent::Error {
                generation,
                message: err.to_string(),
                undo_len: self.undo_stack.len(),
            },
        }
    }

    /// When `inverse` is `Op::AddConnection { connection: removed }` (produced by committing
    /// `Op::RemoveConnection`), reads the bound password into RAM and deletes it from the vault.
    fn delete_secret_if_connection_removed(&self, inverse: &Op) -> Option<Zeroizing<String>> {
        let Op::AddConnection {
            connection: removed,
        } = inverse
        else {
            return None;
        };
        if !removed.password_saved {
            return None;
        }
        let bind = target_bind_hash(removed);
        let saved = get_bound(&*self.secret_store, removed.id.as_str(), &bind)
            .ok()
            .flatten();
        let _ = self.secret_store.delete(removed.id.as_str());
        saved
    }

    fn rollback_secret(&self, id: &str, prev_raw: Option<&str>) {
        match prev_raw {
            Some(raw) => {
                let _ = self.secret_store.set(id, raw);
            }
            None => {
                let _ = self.secret_store.delete(id);
            }
        }
    }
}

fn op_target_connection(op: &Op) -> Option<&db_introspect::saved::SavedConnection> {
    match op {
        Op::AddConnection { connection } | Op::UpdateConnection { connection, .. } => {
            Some(connection)
        }
        _ => None,
    }
}

/// Extracts the previous plaintext password from a previously stored bound JSON envelope when
/// undoing an `UpdateConnection` that replaced an existing password.
fn extract_previous_password(
    inverse: &Op,
    prev_raw: Option<&str>,
) -> Option<Zeroizing<String>> {
    let Op::UpdateConnection {
        connection: prev, ..
    } = inverse
    else {
        return None;
    };
    if !prev.password_saved {
        return None;
    }
    let raw = prev_raw?;
    let parsed: serde_json::Value = serde_json::from_str(raw).ok()?;
    let bind = parsed.get("bind")?.as_str()?;
    if bind != target_bind_hash(prev) {
        return None;
    }
    let pw = parsed.get("pw")?.as_str()?;
    Some(Zeroizing::new(pw.to_owned()))
}

/// Computes the SHA-256 digest of `bytes` for self-write echo detection.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> [u8; SHA256_BYTES] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; SHA256_BYTES];
    out.copy_from_slice(&digest);
    out
}
