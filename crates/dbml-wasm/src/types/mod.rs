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
pub use command::{Command, TextPatch};
pub use saved::{
    ApplySavedOpResult, ConnectionCandidate, LegacyMigrationResult, SavedWasmError, SortedGroupDto,
    SortedViewDto,
};
pub use scene::{
    CardRect, EnumVisual, GroupBox, LayoutMetrics, LayoutParams, LayoutResult, NodeCoordinate,
    RoutedEdge, RoutedLineageEdge, SceneGeometry, TableDimension, TableVisual,
};
