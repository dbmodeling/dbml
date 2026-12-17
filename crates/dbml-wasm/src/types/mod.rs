//! Serializable input and output DTO types for the WebAssembly API.

mod analysis;
mod command;
mod saved;
mod scene;

pub use analysis::{
    AnalysisResult, ConnectionDialect, ConnectionTls, ConnectionUrlError, DiagnosticSeverity,
    DiffResult, ImportResult, ImportWarningDto, MigrationRequest, MigrationResult,
    MigrationWarningDto, ParsedConnectionUrl, WasmDiagnostic,
};
pub use command::{Command, FkTargetDto, TextPatch};
pub use saved::{
    ApplySavedOpResult, ConnectionCandidate, LegacyMigrationResult, SavedWasmError, SortedGroupDto,
    SortedViewDto,
};
pub use scene::{
    CardRect, EnumVisual, GroupBlock, GroupBox, GroupedLink, GroupedLinkKind, LayoutMetrics,
    LayoutParams, LayoutResult, NodeCoordinate, NodeKind, NodeRef, RoutedEdge, RoutedLineageEdge,
    SNAP_AXIS_HORIZONTAL, SNAP_AXIS_VERTICAL, SceneGeometry, SnapGuideDto, SnapOptionsDto,
    SnapResultDto, TableDimension, TableVisual,
};
