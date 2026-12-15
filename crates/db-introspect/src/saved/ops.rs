//! Patch operations (`Op`), inverse generation, and per-entry revision conflict detection.

use serde::{Deserialize, Serialize};

use crate::Dialect;
use crate::constants::{SAVED_CONNECTIONS_VERSION, SAVED_INITIAL_REV};

use super::query::has_name_clash;
use super::{
    ConnectionGroup, ConnectionId, GroupId, SavedConnection, SavedConnections, SavedError,
};

/// First numeric suffix used when [`Op::Duplicate`] generates a copy name.
const DUPLICATE_FIRST_INDEX: usize = 2;

/// Connection membership snapshot carried by [`Op::AddGroup`] to undo [`Op::RemoveGroup`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMemberRef {
    /// Connection identifier that belonged to the removed group.
    pub id: ConnectionId,
    /// Revision that the connection held right after [`Op::RemoveGroup`] ungrouped it.
    pub expected_rev: u64,
}

/// Atomic operation on [`SavedConnections`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Inserts a new saved connection (idempotent: existing `id` returns [`Applied::Noop`]).
    AddConnection {
        /// Connection to insert. Its `rev` is incremented (or initialized to `1` if `0`).
        connection: SavedConnection,
    },
    /// Replaces an existing connection's fields when `expected_rev` matches.
    UpdateConnection {
        /// Updated connection payload (matched by `connection.id`).
        connection: SavedConnection,
        /// Revision the caller observed before editing.
        expected_rev: u64,
    },
    /// Renames an existing connection when `expected_rev` matches. Empty names are ignored (`Noop`).
    Rename {
        /// Target connection identifier.
        id: ConnectionId,
        /// New display name.
        name: String,
        /// Revision the caller observed.
        expected_rev: u64,
    },
    /// Moves a connection to another group (or `None` for ungrouped) when `expected_rev` matches.
    MoveToGroup {
        /// Target connection identifier.
        id: ConnectionId,
        /// Destination group, or `None` for ungrouped. Unknown groups resolve to `None`.
        group: Option<GroupId>,
        /// Revision the caller observed.
        expected_rev: u64,
    },
    /// Creates a copy of an existing connection under `new_id` (clearing `password_saved`).
    Duplicate {
        /// Source connection identifier.
        id: ConnectionId,
        /// Externally generated identifier for the duplicate.
        new_id: ConnectionId,
        /// Optional explicit name; when `None` or blank, generates `<name> (2)`, `<name> (3)`, ...
        #[serde(default)]
        new_name: Option<String>,
    },
    /// Removes a connection when `expected_rev` matches.
    RemoveConnection {
        /// Target connection identifier.
        id: ConnectionId,
        /// Revision the caller observed.
        expected_rev: u64,
    },
    /// Inserts a new group (idempotent: existing `id` returns [`Applied::Noop`]).
    AddGroup {
        /// Group to insert. Its `rev` is incremented (or initialized to `1` if `0`).
        group: ConnectionGroup,
        /// Connections to re-attach to this group (used by the inverse of [`Op::RemoveGroup`]).
        #[serde(default)]
        members: Vec<GroupMemberRef>,
    },
    /// Renames a group when `expected_rev` matches. Empty names are ignored (`Noop`).
    RenameGroup {
        /// Target group identifier.
        id: GroupId,
        /// New group name.
        name: String,
        /// Revision the caller observed.
        expected_rev: u64,
    },
    /// Removes a group when `expected_rev` matches, moving its connections to ungrouped (`None`).
    RemoveGroup {
        /// Target group identifier.
        id: GroupId,
        /// Revision the caller observed.
        expected_rev: u64,
    },
    /// Updates the collapsed state of a group when `expected_rev` matches.
    SetCollapsed {
        /// Target group identifier.
        id: GroupId,
        /// Desired collapsed flag.
        collapsed: bool,
        /// Revision the caller observed.
        expected_rev: u64,
    },
}

/// Outcome of preparing an [`Op::UpdateConnection`] with target-bound password invalidation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionUpdatePlan {
    /// Operation ready to be committed to the store.
    pub op: Op,
    /// `true` when target fields changed without a replacement password and any previously saved
    /// secret should be deleted from the [`crate::secret_store::SecretStore`].
    pub clear_saved_secret: bool,
}

impl Op {
    /// Convenience constructor for creating a brand-new group with no restored members.
    #[must_use]
    pub const fn add_group(group: ConnectionGroup) -> Self {
        Self::AddGroup {
            group,
            members: Vec::new(),
        }
    }

    /// Builds an [`Op::UpdateConnection`] enforcing the target-bound password policy.
    ///
    /// When any target field (`dialect`, `host`, `port`, `user`, `database`, `tls`,
    /// `trust_server_certificate`, `path`) changed relative to `previous` and
    /// `new_password_provided` is `false`, `updated.password_saved` is forced to `false` and
    /// [`ConnectionUpdatePlan::clear_saved_secret`] is `true` if `previous.password_saved` was
    /// `true`.
    #[must_use]
    pub fn update_connection(
        previous: &SavedConnection,
        mut updated: SavedConnection,
        new_password_provided: bool,
    ) -> ConnectionUpdatePlan {
        let changed = super::target_changed(previous, &updated);
        let clear_saved_secret = changed && !new_password_provided && previous.password_saved;
        if changed && !new_password_provided {
            updated.password_saved = false;
        }
        ConnectionUpdatePlan {
            op: Self::UpdateConnection {
                connection: updated,
                expected_rev: previous.rev,
            },
            clear_saved_secret,
        }
    }
}

/// Outcome of [`apply`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Applied {
    /// The operation updated the state and produced an inverse operation for undo.
    Applied {
        /// Operation that undoes this change when revisions still match.
        inverse: Box<Op>,
    },
    /// The target entry did not exist (or the operation was a no-op); state is unchanged.
    Noop,
    /// The target entry's `rev` differed from `expected_rev`; state is unchanged.
    Conflict,
}

impl Applied {
    /// Returns a reference to the inverse [`Op`] when this outcome is [`Applied::Applied`].
    #[must_use]
    pub fn inverse(&self) -> Option<&Op> {
        match self {
            Self::Applied { inverse } => Some(inverse),
            Self::Noop | Self::Conflict => None,
        }
    }

    /// Consumes this outcome and returns the inverse [`Op`] when [`Applied::Applied`].
    #[must_use]
    pub fn into_inverse(self) -> Option<Op> {
        match self {
            Self::Applied { inverse } => Some(*inverse),
            Self::Noop | Self::Conflict => None,
        }
    }

    fn with_inverse(inverse: Op) -> Self {
        Self::Applied {
            inverse: Box::new(inverse),
        }
    }
}

fn ensure_supported_dialect(dialect: Dialect) -> Result<(), SavedError> {
    if dialect == Dialect::Oracle {
        return Err(SavedError::UnsupportedDialect(Dialect::Oracle));
    }
    Ok(())
}

fn normalize_group(groups: &[ConnectionGroup], group: Option<GroupId>) -> Option<GroupId> {
    group.filter(|gid| groups.iter().any(|g| g.id == *gid))
}

fn next_rev(rev: u64) -> u64 {
    rev.saturating_add(1).max(SAVED_INITIAL_REV)
}

fn duplicate_name(
    state: &SavedConnections,
    source: &SavedConnection,
    group: Option<&GroupId>,
) -> String {
    let base = source.name.trim();
    let mut index = DUPLICATE_FIRST_INDEX;
    loop {
        let candidate = if base.is_empty() {
            format!("{index}")
        } else {
            format!("{base} ({index})")
        };
        if !has_name_clash(state, &candidate, group, None) {
            return candidate;
        }
        index += 1;
    }
}

/// Applies `op` to `state` without mutating `state` in place.
///
/// Orphan group references (pointing to a [`GroupId`] absent from `state.groups`) are replaced
/// with `None` ("Sem grupo"). Operations targeting missing entries return [`Applied::Noop`], and
/// stale `expected_rev` values return [`Applied::Conflict`] with the original state untouched.
///
/// # Errors
///
/// Returns [`SavedError::FutureVersion`] if `state.version > SAVED_CONNECTIONS_VERSION`, or
/// [`SavedError::UnsupportedDialect`] if `op` tries to persist [`Dialect::Oracle`].
pub fn apply(state: &SavedConnections, op: &Op) -> Result<(SavedConnections, Applied), SavedError> {
    if state.version > SAVED_CONNECTIONS_VERSION {
        return Err(SavedError::FutureVersion {
            found: state.version,
            supported: SAVED_CONNECTIONS_VERSION,
        });
    }

    let mut next = state.clone();
    let outcome = match op {
        Op::AddConnection { connection } => apply_add_connection(&mut next, connection)?,
        Op::UpdateConnection {
            connection,
            expected_rev,
        } => apply_update_connection(&mut next, connection, *expected_rev)?,
        Op::Rename {
            id,
            name,
            expected_rev,
        } => apply_rename_connection(&mut next, id, name, *expected_rev),
        Op::MoveToGroup {
            id,
            group,
            expected_rev,
        } => apply_move_to_group(&mut next, id, group.as_ref(), *expected_rev),
        Op::Duplicate {
            id,
            new_id,
            new_name,
        } => apply_duplicate(state, &mut next, id, new_id, new_name.as_deref())?,
        Op::RemoveConnection { id, expected_rev } => {
            apply_remove_connection(&mut next, id, *expected_rev)
        }
        Op::AddGroup { group, members } => apply_add_group(&mut next, group, members),
        Op::RenameGroup {
            id,
            name,
            expected_rev,
        } => apply_rename_group(&mut next, id, name, *expected_rev),
        Op::RemoveGroup { id, expected_rev } => apply_remove_group(&mut next, id, *expected_rev),
        Op::SetCollapsed {
            id,
            collapsed,
            expected_rev,
        } => apply_set_collapsed(&mut next, id, *collapsed, *expected_rev),
    };
    Ok((next, outcome))
}

fn apply_add_connection(
    next: &mut SavedConnections,
    connection: &SavedConnection,
) -> Result<Applied, SavedError> {
    ensure_supported_dialect(connection.dialect)?;
    if next.connections.iter().any(|c| c.id == connection.id) {
        return Ok(Applied::Noop);
    }
    let mut added = connection.clone();
    added.group = normalize_group(&next.groups, added.group);
    added.rev = next_rev(added.rev);
    let inverse = Op::RemoveConnection {
        id: added.id.clone(),
        expected_rev: added.rev,
    };
    next.connections.push(added);
    Ok(Applied::with_inverse(inverse))
}

fn apply_update_connection(
    next: &mut SavedConnections,
    connection: &SavedConnection,
    expected_rev: u64,
) -> Result<Applied, SavedError> {
    ensure_supported_dialect(connection.dialect)?;
    let Some(pos) = next.connections.iter().position(|c| c.id == connection.id) else {
        return Ok(Applied::Noop);
    };
    if next.connections[pos].rev != expected_rev {
        return Ok(Applied::Conflict);
    }
    let previous = next.connections[pos].clone();
    let new_rev = next_rev(previous.rev);
    let mut updated = connection.clone();
    updated.group = normalize_group(&next.groups, updated.group);
    updated.rev = new_rev;
    next.connections[pos] = updated;
    Ok(Applied::with_inverse(Op::UpdateConnection {
        connection: previous,
        expected_rev: new_rev,
    }))
}

fn apply_rename_connection(
    next: &mut SavedConnections,
    id: &ConnectionId,
    name: &str,
    expected_rev: u64,
) -> Applied {
    let Some(conn) = next.connections.iter_mut().find(|c| c.id == *id) else {
        return Applied::Noop;
    };
    if conn.rev != expected_rev {
        return Applied::Conflict;
    }
    if name.trim().is_empty() || conn.name == name {
        return Applied::Noop;
    }
    let old_name = std::mem::replace(&mut conn.name, name.to_owned());
    conn.rev = next_rev(conn.rev);
    Applied::with_inverse(Op::Rename {
        id: id.clone(),
        name: old_name,
        expected_rev: conn.rev,
    })
}

fn apply_move_to_group(
    next: &mut SavedConnections,
    id: &ConnectionId,
    group: Option<&GroupId>,
    expected_rev: u64,
) -> Applied {
    let resolved = normalize_group(&next.groups, group.cloned());
    let Some(conn) = next.connections.iter_mut().find(|c| c.id == *id) else {
        return Applied::Noop;
    };
    if conn.rev != expected_rev {
        return Applied::Conflict;
    }
    if conn.group == resolved {
        return Applied::Noop;
    }
    let old_group = std::mem::replace(&mut conn.group, resolved);
    conn.rev = next_rev(conn.rev);
    Applied::with_inverse(Op::MoveToGroup {
        id: id.clone(),
        group: old_group,
        expected_rev: conn.rev,
    })
}

fn apply_duplicate(
    state: &SavedConnections,
    next: &mut SavedConnections,
    id: &ConnectionId,
    new_id: &ConnectionId,
    new_name: Option<&str>,
) -> Result<Applied, SavedError> {
    let Some(source) = state.connections.iter().find(|c| c.id == *id) else {
        return Ok(Applied::Noop);
    };
    ensure_supported_dialect(source.dialect)?;
    if state.connections.iter().any(|c| c.id == *new_id) {
        return Ok(Applied::Noop);
    }
    let group = normalize_group(&next.groups, source.group.clone());
    let name = match new_name {
        Some(explicit) if !explicit.trim().is_empty() => explicit.to_owned(),
        _ => duplicate_name(state, source, group.as_ref()),
    };
    let mut copy = source.clone();
    copy.id = new_id.clone();
    copy.name = name;
    copy.group = group;
    // Keychain entries are keyed by ConnectionId, so a new id has no stored password yet.
    copy.password_saved = false;
    copy.rev = SAVED_INITIAL_REV;
    let inverse = Op::RemoveConnection {
        id: copy.id.clone(),
        expected_rev: copy.rev,
    };
    next.connections.push(copy);
    Ok(Applied::with_inverse(inverse))
}

fn apply_remove_connection(
    next: &mut SavedConnections,
    id: &ConnectionId,
    expected_rev: u64,
) -> Applied {
    let Some(pos) = next.connections.iter().position(|c| c.id == *id) else {
        return Applied::Noop;
    };
    if next.connections[pos].rev != expected_rev {
        return Applied::Conflict;
    }
    let removed = next.connections.remove(pos);
    Applied::with_inverse(Op::AddConnection {
        connection: removed,
    })
}

fn apply_add_group(
    next: &mut SavedConnections,
    group: &ConnectionGroup,
    members: &[GroupMemberRef],
) -> Applied {
    if next.groups.iter().any(|g| g.id == group.id) {
        return Applied::Noop;
    }
    // Verify all member revisions before mutating state so conflicts leave state untouched.
    for member in members {
        if let Some(conn) = next.connections.iter().find(|c| c.id == member.id)
            && conn.rev != member.expected_rev
        {
            return Applied::Conflict;
        }
    }
    let mut added = group.clone();
    added.rev = next_rev(added.rev);
    let group_id = added.id.clone();
    let group_rev = added.rev;
    next.groups.push(added);
    for member in members {
        if let Some(conn) = next.connections.iter_mut().find(|c| c.id == member.id) {
            conn.group = Some(group_id.clone());
            conn.rev = next_rev(conn.rev);
        }
    }
    Applied::with_inverse(Op::RemoveGroup {
        id: group_id,
        expected_rev: group_rev,
    })
}

fn apply_rename_group(
    next: &mut SavedConnections,
    id: &GroupId,
    name: &str,
    expected_rev: u64,
) -> Applied {
    let Some(group) = next.groups.iter_mut().find(|g| g.id == *id) else {
        return Applied::Noop;
    };
    if group.rev != expected_rev {
        return Applied::Conflict;
    }
    if name.trim().is_empty() || group.name == name {
        return Applied::Noop;
    }
    let old_name = std::mem::replace(&mut group.name, name.to_owned());
    group.rev = next_rev(group.rev);
    Applied::with_inverse(Op::RenameGroup {
        id: id.clone(),
        name: old_name,
        expected_rev: group.rev,
    })
}

fn apply_remove_group(next: &mut SavedConnections, id: &GroupId, expected_rev: u64) -> Applied {
    let Some(pos) = next.groups.iter().position(|g| g.id == *id) else {
        return Applied::Noop;
    };
    if next.groups[pos].rev != expected_rev {
        return Applied::Conflict;
    }
    let removed = next.groups.remove(pos);
    let mut members = Vec::new();
    for conn in &mut next.connections {
        if conn.group.as_ref() == Some(id) {
            conn.group = None;
            conn.rev = next_rev(conn.rev);
            members.push(GroupMemberRef {
                id: conn.id.clone(),
                expected_rev: conn.rev,
            });
        }
    }
    Applied::with_inverse(Op::AddGroup {
        group: removed,
        members,
    })
}

fn apply_set_collapsed(
    next: &mut SavedConnections,
    id: &GroupId,
    collapsed: bool,
    expected_rev: u64,
) -> Applied {
    let Some(group) = next.groups.iter_mut().find(|g| g.id == *id) else {
        return Applied::Noop;
    };
    if group.rev != expected_rev {
        return Applied::Conflict;
    }
    if group.collapsed == collapsed {
        return Applied::Noop;
    }
    let old_collapsed = std::mem::replace(&mut group.collapsed, collapsed);
    group.rev = next_rev(group.rev);
    Applied::with_inverse(Op::SetCollapsed {
        id: id.clone(),
        collapsed: old_collapsed,
        expected_rev: group.rev,
    })
}
