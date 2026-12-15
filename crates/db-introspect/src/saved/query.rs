//! Pure query, naming, duplicate detection, search, and natural sorting helpers.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::constants::{DEFAULT_HOST, SUGGEST_SQLITE_FALLBACK};
use crate::{ConnectionParams, Dialect};

use super::{ConnectionGroup, ConnectionId, GroupId, SavedConnection, SavedConnections};

/// Groups and connections ordered for UI rendering (natural alphabetical order, ungrouped last).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortedView<'a> {
    /// Named groups in natural alphabetical order, each with naturally sorted connections.
    pub groups: Vec<SortedGroup<'a>>,
    /// Connections without a valid group, in natural alphabetical order.
    pub ungrouped: Vec<&'a SavedConnection>,
}

/// One group and its connections in natural alphabetical order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortedGroup<'a> {
    /// Group metadata.
    pub group: &'a ConnectionGroup,
    /// Connections in this group, sorted by name in natural alphabetical order.
    pub connections: Vec<&'a SavedConnection>,
}

/// Suggests a default display name for `params`: `user@host/db` for network databases or the
/// file name for SQLite.
#[must_use]
pub fn suggest_name(params: &ConnectionParams) -> String {
    if params.dialect == Dialect::Sqlite {
        let trimmed = params.path.trim();
        let file = trimmed
            .rsplit(['/', '\\'])
            .find(|segment| !segment.is_empty())
            .unwrap_or(SUGGEST_SQLITE_FALLBACK);
        return file.to_owned();
    }

    let user = params.user.trim();
    let host = match params.host.trim() {
        "" => DEFAULT_HOST,
        h => h,
    };
    let db = params.database.trim();

    match (user.is_empty(), db.is_empty()) {
        (false, false) => format!("{user}@{host}/{db}"),
        (false, true) => format!("{user}@{host}"),
        (true, false) => format!("{host}/{db}"),
        (true, true) => host.to_owned(),
    }
}

fn normalized_host(host: &str) -> &str {
    match host.trim() {
        "" => DEFAULT_HOST,
        h => h,
    }
}

fn effective_port(dialect: Dialect, port: Option<u16>) -> Option<u16> {
    port.or_else(|| ConnectionParams::default_port(dialect))
}

/// Finds an existing saved connection targeting the same engine, host, port, database, and user
/// (or the same file path for SQLite).
///
/// Pass `exclude` when editing an existing connection so it does not match itself.
#[must_use]
pub fn find_duplicate<'a>(
    state: &'a SavedConnections,
    params: &ConnectionParams,
    exclude: Option<&ConnectionId>,
) -> Option<&'a SavedConnection> {
    state.connections.iter().find(|conn| {
        if exclude == Some(&conn.id) || conn.dialect != params.dialect {
            return false;
        }
        if params.dialect == Dialect::Sqlite {
            return conn.path.trim() == params.path.trim();
        }
        normalized_host(&conn.host).eq_ignore_ascii_case(normalized_host(&params.host))
            && effective_port(conn.dialect, conn.port)
                == effective_port(params.dialect, params.port)
            && conn.database.trim() == params.database.trim()
            && conn.user.trim() == params.user.trim()
    })
}

fn resolved_group<'a>(
    groups: &'a [ConnectionGroup],
    group: Option<&'a GroupId>,
) -> Option<&'a GroupId> {
    group.filter(|gid| groups.iter().any(|g| g.id == **gid))
}

/// Returns `true` when another connection in the same group already uses `name`
/// (case-insensitive, trimmed).
#[must_use]
pub fn has_name_clash(
    state: &SavedConnections,
    name: &str,
    group: Option<&GroupId>,
    exclude: Option<&ConnectionId>,
) -> bool {
    let needle = name.trim();
    if needle.is_empty() {
        return false;
    }
    let needle_lower = needle.to_lowercase();
    let target_group = resolved_group(&state.groups, group);
    state.connections.iter().any(|conn| {
        if exclude == Some(&conn.id) {
            return false;
        }
        let conn_group = resolved_group(&state.groups, conn.group.as_ref());
        conn_group == target_group && conn.name.trim().to_lowercase() == needle_lower
    })
}

/// Searches saved connections by name, host, database, SQLite path, or group name
/// (case-insensitive), returning matches in natural alphabetical order.
#[must_use]
pub fn search<'a>(state: &'a SavedConnections, query: &str) -> Vec<&'a SavedConnection> {
    let needle = query.trim().to_lowercase();
    let group_names: HashMap<&str, String> = state
        .groups
        .iter()
        .map(|g| (g.id.as_str(), g.name.to_lowercase()))
        .collect();

    let mut matches: Vec<&SavedConnection> = state
        .connections
        .iter()
        .filter(|conn| {
            if needle.is_empty() {
                return true;
            }
            let group_matches = conn
                .group
                .as_ref()
                .and_then(|gid| group_names.get(gid.as_str()))
                .is_some_and(|gname| gname.contains(&needle));
            let path_matches =
                conn.dialect == Dialect::Sqlite && conn.path.to_lowercase().contains(&needle);

            conn.name.to_lowercase().contains(&needle)
                || conn.host.to_lowercase().contains(&needle)
                || conn.database.to_lowercase().contains(&needle)
                || path_matches
                || group_matches
        })
        .collect();

    matches.sort_by(|a, b| {
        natural_cmp(&a.name, &b.name).then_with(|| a.id.as_str().cmp(b.id.as_str()))
    });
    matches
}

/// Builds the grouped tree view in natural alphabetical order, placing ungrouped (and orphaned)
/// connections last.
#[must_use]
pub fn sorted_view(state: &SavedConnections) -> SortedView<'_> {
    let mut sorted_groups: Vec<&ConnectionGroup> = state.groups.iter().collect();
    sorted_groups.sort_by(|a, b| {
        natural_cmp(&a.name, &b.name).then_with(|| a.id.as_str().cmp(b.id.as_str()))
    });

    let mut by_group: HashMap<&str, Vec<&SavedConnection>> = HashMap::new();
    for g in &sorted_groups {
        by_group.insert(g.id.as_str(), Vec::new());
    }

    let mut ungrouped = Vec::new();
    for conn in &state.connections {
        if let Some(gid) = conn.group.as_ref()
            && let Some(bucket) = by_group.get_mut(gid.as_str())
        {
            bucket.push(conn);
        } else {
            ungrouped.push(conn);
        }
    }

    let cmp_conns = |a: &&SavedConnection, b: &&SavedConnection| {
        natural_cmp(&a.name, &b.name).then_with(|| a.id.as_str().cmp(b.id.as_str()))
    };

    ungrouped.sort_by(cmp_conns);

    let groups = sorted_groups
        .into_iter()
        .map(|group| {
            let mut connections = by_group.remove(group.id.as_str()).unwrap_or_default();
            connections.sort_by(cmp_conns);
            SortedGroup { group, connections }
        })
        .collect();

    SortedView { groups, ungrouped }
}

/// Natural alphabetical comparator: case-insensitive primary comparison with integer-aware digit
/// runs (so `"db-2"` precedes `"db-10"`) and deterministic raw-text tie-breaking.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    natural_cmp_case(a, b, false).then_with(|| natural_cmp_case(a, b, true))
}

fn natural_cmp_case(a: &str, b: &str, case_sensitive: bool) -> Ordering {
    let mut ai = a;
    let mut bi = b;

    while !ai.is_empty() && !bi.is_empty() {
        let a_digit = ai.as_bytes()[0].is_ascii_digit();
        let b_digit = bi.as_bytes()[0].is_ascii_digit();

        if a_digit && b_digit {
            let (da, a_rest) = split_digits(ai);
            let (db, b_rest) = split_digits(bi);
            let ord = cmp_digit_runs(da, db);
            if ord != Ordering::Equal {
                return ord;
            }
            ai = a_rest;
            bi = b_rest;
            continue;
        }

        let Some(ac) = ai.chars().next() else {
            break;
        };
        let Some(bc) = bi.chars().next() else {
            break;
        };
        let ord = if case_sensitive {
            ac.cmp(&bc)
        } else {
            ac.to_lowercase().cmp(bc.to_lowercase())
        };
        if ord != Ordering::Equal {
            return ord;
        }
        ai = &ai[ac.len_utf8()..];
        bi = &bi[bc.len_utf8()..];
    }

    ai.len().cmp(&bi.len())
}

fn split_digits(s: &str) -> (&str, &str) {
    let end = s
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(s.len());
    (&s[..end], &s[end..])
}

fn cmp_digit_runs(a: &str, b: &str) -> Ordering {
    let ta = a.trim_start_matches('0');
    let tb = b.trim_start_matches('0');
    ta.len()
        .cmp(&tb.len())
        .then_with(|| ta.cmp(tb))
        .then_with(|| a.len().cmp(&b.len()))
}
