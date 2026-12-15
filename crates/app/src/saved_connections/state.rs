//! UI/model state for the Saved Connections panel, preserved by `ConnectionId` across reloads.

use db_introspect::saved::{ConnectionId, SavedConnection, SavedConnections};

use super::queue::OpEvent;
use super::weak_tls::WeakTlsAckTracker;

/// Tracks which saved connection produced the currently open DBML document (D8 / ticket 21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentOrigin {
    /// Saved connection identifier used during introspection.
    pub connection_id: ConnectionId,
    /// Revision of the saved connection at the time of introspection.
    pub rev: u64,
}

/// Comparison of [`DocumentOrigin`] against the current [`SavedConnections`] snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginStatus {
    /// The current document was not produced from a saved connection.
    None,
    /// The origin connection still exists at the exact same revision.
    Current {
        /// Saved connection identifier.
        connection_id: ConnectionId,
        /// Matching revision.
        rev: u64,
    },
    /// The origin connection was edited since the document was introspected.
    Stale {
        /// Saved connection identifier.
        connection_id: ConnectionId,
        /// Revision recorded when the document was introspected.
        origin_rev: u64,
        /// Current revision in `connections.json`.
        current_rev: u64,
    },
    /// The origin connection was removed from `connections.json`.
    Missing {
        /// Saved connection identifier that no longer exists.
        connection_id: ConnectionId,
    },
}

/// Optimistic-concurrency conflict notice surfaced to the panel UI (ticket 21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictNotice {
    /// Monotonic queue generation that observed the conflict.
    pub generation: u64,
}

/// In-memory UI/model state synchronized with the serial [`super::queue::OpQueue`].
#[derive(Debug, Clone, Default)]
pub struct SavedConnectionsState {
    /// Latest persisted snapshot of `connections.json`.
    pub connections: SavedConnections,
    /// Highest queue generation applied to this state; older events are ignored.
    pub applied_generation: u64,
    /// Currently selected connection id, preserved across reloads while the id exists.
    pub selected_id: Option<ConnectionId>,
    /// Active inline rename draft `(connection_id, draft_text)`, preserved across reloads while
    /// the connection still exists.
    pub renaming: Option<(ConnectionId, String)>,
    /// Current panel search filter text, always preserved across reloads.
    pub search_query: String,
    /// In-memory weak-TLS confirmations keyed by `(ConnectionId, rev)`.
    pub weak_tls_ack: WeakTlsAckTracker,
    /// Saved connection that generated the active DBML document, if any.
    pub document_origin: Option<DocumentOrigin>,
    /// Number of entries currently on the worker's undo stack.
    pub undo_len: usize,
    /// Most recent error message produced by the worker, cleared on the next successful update.
    pub last_error: Option<String>,
    /// Most recent optimistic-concurrency conflict notice.
    pub last_conflict: Option<ConflictNotice>,
}

impl SavedConnectionsState {
    /// Creates an empty initial state with generation `0`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies an [`OpEvent`] only when `event.generation() > self.applied_generation`.
    ///
    /// Returns `true` if the event was accepted (newer generation), or `false` if it was
    /// discarded as stale.
    pub fn apply_event(&mut self, event: &OpEvent) -> bool {
        let generation = event.generation();
        if generation <= self.applied_generation {
            return false;
        }
        self.applied_generation = generation;

        match event {
            OpEvent::StateUpdated {
                state, undo_len, ..
            } => {
                self.replace_snapshot(state.clone());
                self.undo_len = *undo_len;
                self.last_error = None;
            }
            OpEvent::EchoIgnored { undo_len, .. } | OpEvent::Noop { undo_len, .. } => {
                self.undo_len = *undo_len;
            }
            OpEvent::Conflict {
                latest, undo_len, ..
            } => {
                self.replace_snapshot(latest.clone());
                self.undo_len = *undo_len;
                self.last_conflict = Some(ConflictNotice { generation });
            }
            OpEvent::Error {
                message, undo_len, ..
            } => {
                self.undo_len = *undo_len;
                self.last_error = Some(message.clone());
            }
        }
        true
    }

    /// Replaces the connections snapshot while preserving UI state keyed by [`ConnectionId`].
    fn replace_snapshot(&mut self, next: SavedConnections) {
        self.connections = next;

        if let Some(selected) = &self.selected_id
            && !self
                .connections
                .connections
                .iter()
                .any(|c| c.id == *selected)
        {
            self.selected_id = None;
        }

        if let Some((rename_id, _)) = &self.renaming
            && !self
                .connections
                .connections
                .iter()
                .any(|c| c.id == *rename_id)
        {
            self.renaming = None;
        }

        self.weak_tls_ack
            .retain_connections(&self.connections.connections);
    }

    /// Looks up a saved connection by identifier in the current snapshot.
    #[must_use]
    pub fn connection(&self, id: &ConnectionId) -> Option<&SavedConnection> {
        self.connections.connections.iter().find(|c| c.id == *id)
    }

    /// Sets the selected connection id.
    pub fn select(&mut self, id: Option<ConnectionId>) {
        self.selected_id = id;
    }

    /// Starts an inline rename session for `id` with `initial_draft`.
    pub fn begin_rename(&mut self, id: ConnectionId, initial_draft: impl Into<String>) {
        self.renaming = Some((id, initial_draft.into()));
    }

    /// Updates the active inline rename draft text if a rename session is open.
    pub fn update_rename_draft(&mut self, draft: impl Into<String>) {
        if let Some((_, current)) = &mut self.renaming {
            *current = draft.into();
        }
    }

    /// Cancels the active inline rename session.
    pub fn cancel_rename(&mut self) {
        self.renaming = None;
    }

    /// Updates the panel search query.
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search_query = query.into();
    }

    /// Records user confirmation for connecting to a remote weak-TLS connection at `rev`.
    pub fn acknowledge_weak_tls(&mut self, id: ConnectionId, rev: u64) {
        self.weak_tls_ack.acknowledge(id, rev);
    }

    /// Returns `true` if `id` exists and currently requires inline weak-TLS confirmation.
    #[must_use]
    pub fn needs_weak_tls_confirmation(&self, id: &ConnectionId) -> bool {
        self.connection(id)
            .is_some_and(|conn| self.weak_tls_ack.needs_confirmation(conn))
    }

    /// Sets or clears the saved connection origin for the active DBML document.
    pub fn set_document_origin(&mut self, origin: Option<DocumentOrigin>) {
        self.document_origin = origin;
    }

    /// Evaluates whether the active document's origin is current, stale, or missing.
    #[must_use]
    pub fn origin_status(&self) -> OriginStatus {
        let Some(origin) = &self.document_origin else {
            return OriginStatus::None;
        };
        match self.connection(&origin.connection_id) {
            Some(conn) if conn.rev == origin.rev => OriginStatus::Current {
                connection_id: origin.connection_id.clone(),
                rev: origin.rev,
            },
            Some(conn) => OriginStatus::Stale {
                connection_id: origin.connection_id.clone(),
                origin_rev: origin.rev,
                current_rev: conn.rev,
            },
            None => OriginStatus::Missing {
                connection_id: origin.connection_id.clone(),
            },
        }
    }

    /// Returns `true` when `id` is the saved connection currently backing the open document.
    #[must_use]
    pub fn is_connection_in_use(&self, id: &ConnectionId) -> bool {
        self.document_origin
            .as_ref()
            .is_some_and(|origin| origin.connection_id == *id)
    }

    /// Returns `true` when at least one undo entry is available in the worker.
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.undo_len > 0
    }

    /// Takes and clears the latest conflict notice, if any.
    pub fn take_conflict(&mut self) -> Option<ConflictNotice> {
        self.last_conflict.take()
    }
}
