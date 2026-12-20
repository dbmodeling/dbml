//! Shared ACP (Agent Client Protocol) v1 client runtime for DB Modeling.

#![deny(missing_docs)]

pub mod constants;
pub mod error;
pub mod fs_guard;
pub mod history;
pub mod path_env;
pub mod protocol;
pub mod registry;
pub mod session;

pub use error::AcpError;
pub use fs_guard::{WorkspaceFsGuard, is_layout_sidecar};
pub use history::{
    SavedAcpSession, SavedChatMessage, delete_saved_session, load_saved_sessions, now_unix_secs,
    persist_saved_sessions, upsert_saved_session,
};
pub use path_env::refresh_user_path;
pub use protocol::{
    AgentCommand, AgentEvent, AgentProfile, AuthMethodDto, CommandDto, ConfigChoiceDto,
    ConfigOptionDto, ConnectionState, InstallProgressDto, PermissionDecision, PermissionOptionDto,
    PlanEntryDto, SchemaContext, SchemaDiagnostic, SessionModeDto, ToolDiffDto,
};
pub use registry::{
    AgentDiscovery, DiscoveredAgent, discover_agents, discover_agents_report,
    discover_agents_with_registry, discover_agents_with_registry_report, ensure_agent_installed,
    ensure_agent_installed_cancellable, ensure_agent_installed_with_progress,
    fetch_registry_agents, filter_agents, is_executable_available, mark_agent_installed,
    merge_discovered_agents, parse_registry_json, unmark_agent_installed,
};
pub use session::{
    AcpSessionHandle, DiskFileHooks, WorkspaceFileHooks, spawn_acp_session,
    spawn_acp_session_with_transport, spawn_acp_session_with_transport_resuming,
};
