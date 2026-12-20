//! DTOs de layout e geometria da cena.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Position and size of a card, in world pixels.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CardRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Card width.
    pub w: f32,
    /// Card height.
    pub h: f32,
}

impl From<CardRect> for layout::Rect {
    fn from(r: CardRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        }
    }
}

/// Options for [`crate::snap_drag_rect`].
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct SnapOptionsDto {
    /// Enable smart alignment guides.
    #[serde(default = "default_true")]
    pub smart_guides: bool,
    /// Enable grid snap fallback.
    #[serde(default)]
    pub grid_snap: bool,
    /// Grid increment in world pixels.
    #[serde(default = "default_grid_step")]
    pub grid_step: f32,
    /// Smart-guide capture threshold in world pixels.
    #[serde(default = "default_snap_threshold")]
    pub threshold: f32,
}

const fn default_true() -> bool {
    true
}

const fn default_grid_step() -> f32 {
    layout::GRID_SNAP_STEP
}

const fn default_snap_threshold() -> f32 {
    layout::SMART_GUIDE_THRESHOLD
}

impl From<SnapOptionsDto> for layout::SnapOptions {
    fn from(o: SnapOptionsDto) -> Self {
        Self {
            smart_guides: o.smart_guides,
            grid_snap: o.grid_snap,
            grid_step: o.grid_step,
            threshold: o.threshold,
        }
    }
}

/// Axis identifier for vertical snap guides.
pub const SNAP_AXIS_VERTICAL: &str = "vertical";
/// Axis identifier for horizontal snap guides.
pub const SNAP_AXIS_HORIZONTAL: &str = "horizontal";

/// Guide segment returned by [`crate::snap_drag_rect`].
#[derive(Debug, Clone, Copy, Serialize)]
pub struct SnapGuideDto {
    /// `"vertical"` or `"horizontal"`.
    pub axis: &'static str,
    /// Fixed X (vertical) or Y (horizontal) coordinate.
    pub coord: f32,
    /// Start coordinate along the perpendicular axis.
    pub start: f32,
    /// End coordinate along the perpendicular axis.
    pub end: f32,
}

/// Result returned by [`crate::snap_drag_rect`].
#[derive(Debug, Clone, Serialize)]
pub struct SnapResultDto {
    /// Snapped X coordinate.
    pub x: f32,
    /// Snapped Y coordinate.
    pub y: f32,
    /// Temporary smart guide segments.
    pub guides: Vec<SnapGuideDto>,
}

/// Dimensions of a table card for auto-layout computation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableDimension {
    /// Table name.
    pub name: String,
    /// Card width in world pixels.
    pub width: f32,
    /// Card height in world pixels.
    pub height: f32,
}

/// Optional input parameters for auto-layout computation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LayoutParams {
    /// Explicit table dimensions; falls back to defaults when empty.
    #[serde(default)]
    pub tables: Vec<TableDimension>,
    /// Optional horizontal gap between layers.
    pub gap_x: Option<f32>,
    /// Optional vertical gap between stacked cards.
    pub gap_y: Option<f32>,
    /// Optional outer margin.
    pub margin: Option<f32>,
}

/// Calculated 2D coordinate of a table node.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NodeCoordinate {
    /// Horizontal world coordinate.
    pub x: f32,
    /// Vertical world coordinate.
    pub y: f32,
}

/// Output of the auto-layout algorithm.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutResult {
    /// Map of table name to computed top-left world coordinate.
    pub positions: HashMap<String, NodeCoordinate>,
}

/// Orthogonally routed edge in world coordinates (`z = 1.0`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutedEdge {
    /// Source table name.
    pub from_table: String,
    /// Source column name.
    pub from_col: String,
    /// Target table name.
    pub to_table: String,
    /// Target column name.
    pub to_col: String,
    /// Relationship cardinality kind.
    pub kind: schema::RefKind,
    /// Optional `ON DELETE` referential action.
    pub on_delete: Option<schema::RefAction>,
    /// Optional `ON UPDATE` referential action.
    pub on_update: Option<schema::RefAction>,
    /// Anchor start X coordinate.
    pub ax: f32,
    /// Anchor start Y coordinate.
    pub ay: f32,
    /// Anchor end X coordinate.
    pub bx: f32,
    /// Anchor end Y coordinate.
    pub by: f32,
    /// Exit side direction (`+1.0` right, `-1.0` left).
    pub sa: f32,
    /// Entry side direction (`+1.0` right, `-1.0` left).
    pub sb: f32,
    /// Polyline waypoints in world coordinates.
    pub points: Vec<NodeCoordinate>,
    /// SVG path string (`M ... L ... Q ...`) with 8px rounded corners.
    pub svg_path: String,
    /// Caminho desenhado sem estilo: curva automática, ou rota que desvia dos outros cartões.
    pub auto_path: String,
    /// Ponto médio de `auto_path` (alça de edição da relação).
    pub auto_mid: NodeCoordinate,
    /// Cardinality symbol near the start endpoint.
    pub start_label: String,
    /// World position of `start_label`.
    pub start_label_pos: NodeCoordinate,
    /// Cardinality symbol near the end endpoint.
    pub end_label: String,
    /// World position of `end_label`.
    pub end_label_pos: NodeCoordinate,
    /// Combined cardinality label (e.g., `N:1`).
    pub cardinality: String,
}

/// Bounding box of a `TableGroup` in world coordinates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupBox {
    /// Group name.
    pub name: String,
    /// Left X coordinate.
    pub x: f32,
    /// Top Y coordinate.
    pub y: f32,
    /// Box width.
    pub w: f32,
    /// Box height.
    pub h: f32,
    /// Resolved hex color.
    pub color: String,
    /// Number of member tables.
    pub count: usize,
    /// Member table names.
    pub tables: Vec<String>,
}

/// Block that replaces the tables of a collapsed `TableGroup` (#196).
///
/// The rectangle sits at the top-left corner of the box of the hidden tables and has a fixed size.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupBlock {
    /// Group name.
    pub group: String,
    /// Left X coordinate.
    pub x: f32,
    /// Top Y coordinate.
    pub y: f32,
    /// Block width.
    pub w: f32,
    /// Block height.
    pub h: f32,
    /// Resolved hex color (`[color]` of the group, or the palette color of its position).
    pub color: String,
    /// Number of tables hidden by the block.
    pub count: usize,
    /// Qualified names of the hidden tables.
    pub tables: Vec<String>,
}

/// Kind of a visible node of the diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    /// A table card.
    Table,
    /// The block of a collapsed group.
    GroupBlock,
}

/// Reference to a visible node: a table (qualified name) or the block of a group (group name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeRef {
    /// Node kind.
    pub kind: NodeKind,
    /// Qualified table name or group name, according to `kind`.
    pub name: String,
}

/// What a grouped link stands for; relations and lineage never mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupedLinkKind {
    /// `Ref` relations.
    Relation,
    /// `Dep` data lineage.
    Lineage,
}

/// Link that touches a collapsed-group block: every relation (or lineage edge) between the same
/// pair of visible nodes becomes one link, with `count` as the counter. It has no cardinality and
/// is not editable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupedLink {
    /// Relations or lineage.
    pub kind: GroupedLinkKind,
    /// Origin node (that of the first grouped relation, or the upstream one for lineage).
    pub from: NodeRef,
    /// Destination node.
    pub to: NodeRef,
    /// Number of grouped relations; the counter is shown only when greater than 1.
    pub count: usize,
    /// Start X coordinate.
    pub ax: f32,
    /// Start Y coordinate.
    pub ay: f32,
    /// End X coordinate.
    pub bx: f32,
    /// End Y coordinate.
    pub by: f32,
    /// Exit side direction (`+1.0` right, `-1.0` left).
    pub sa: f32,
    /// Entry side direction (`+1.0` right, `-1.0` left).
    pub sb: f32,
    /// Orthogonal polyline waypoints in world coordinates.
    pub points: Vec<NodeCoordinate>,
    /// Rounded SVG path string (`M ... L ... Q ...`).
    pub svg_path: String,
    /// Where the counter is drawn (half of the route length).
    pub label_pos: NodeCoordinate,
    /// Custom hex color of the first lineage declaration, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Computed visual metadata for a table card.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableVisual {
    /// Qualified table name (`schema.table` or `table`).
    pub name: String,
    /// Optional schema / namespace name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Left X coordinate.
    pub x: f32,
    /// Top Y coordinate.
    pub y: f32,
    /// Card width.
    pub w: f32,
    /// Card height.
    pub h: f32,
    /// Resolved header tint color, if any.
    pub tint: Option<String>,
    /// Containing group name, if any.
    pub group: Option<String>,
    /// Names of foreign-key columns in this table.
    pub fk_columns: Vec<String>,
    /// Columns hidden by the detail level of the card (empty at full detail).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_columns: Vec<String>,
    /// Name of the collapsed group whose block hides this table (position is kept, nothing is drawn).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed_in: Option<String>,
}

/// Computed visual metadata for an `Enum` card.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnumVisual {
    /// Enum name.
    pub name: String,
    /// Left X coordinate.
    pub x: f32,
    /// Top Y coordinate.
    pub y: f32,
    /// Card width.
    pub w: f32,
    /// Card height.
    pub h: f32,
    /// Ordered enum value names.
    pub values: Vec<String>,
    /// Table names containing columns that reference this enum.
    pub referenced_by: Vec<String>,
}

/// Orthogonally routed data lineage (`Dep`) edge in world coordinates (D10).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutedLineageEdge {
    /// Upstream (source) qualified table name.
    pub upstream_table: String,
    /// Optional upstream column name (`None` for table-level lineage).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_column: Option<String>,
    /// Downstream (target) qualified table name.
    pub downstream_table: String,
    /// Optional downstream column name (`None` for table-level lineage).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downstream_column: Option<String>,
    /// Optional custom hex color (`color: #hex`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Optional dependency note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Start X coordinate.
    pub ax: f32,
    /// Start Y coordinate.
    pub ay: f32,
    /// End X coordinate.
    pub bx: f32,
    /// End Y coordinate.
    pub by: f32,
    /// Entry side direction (`+1.0` right, `-1.0` left) for drawing the arrowhead.
    pub sb: f32,
    /// Orthogonal polyline waypoints in world coordinates.
    pub points: Vec<NodeCoordinate>,
    /// Rounded SVG path string (`M ... L ... Q ...`).
    pub svg_path: String,
}

/// Complete scene geometry calculated to match `crates/app/src/canvas.rs`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneGeometry {
    /// Table and enum (`enum:<name>`) positions.
    pub positions: HashMap<String, NodeCoordinate>,
    /// Visual metadata for each table.
    pub tables: Vec<TableVisual>,
    /// Visual metadata for each enum card.
    #[serde(default)]
    pub enums: Vec<EnumVisual>,
    /// Bounding boxes for each group.
    pub groups: Vec<GroupBox>,
    /// Orthogonally routed relationship edges.
    pub edges: Vec<RoutedEdge>,
    /// Orthogonally routed data lineage (`Dep`) edges (D10).
    #[serde(default)]
    pub lineage_edges: Vec<RoutedLineageEdge>,
    /// Blocks of the collapsed groups (empty when none is collapsed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<GroupBlock>,
    /// Links that touch a block, grouped by pair of nodes (empty when none is collapsed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grouped_links: Vec<GroupedLink>,
}

/// Métricas canônicas de geometria (px de mundo) compartilhadas por todo renderer.
///
/// Um cartão com `n` colunas tem altura `header_h + row_h * n + card_footer_h`; a âncora da
/// `i`-ésima coluna numa aresta fica em `y + header_h + row_top_offset + row_h * (i + 0.5)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LayoutMetrics {
    /// Largura do cartão de tabela ou enum.
    pub card_w: f32,
    /// Altura do cabeçalho do cartão.
    pub header_h: f32,
    /// Altura de uma linha de coluna (ou de valor de enum).
    pub row_h: f32,
    /// Margem interna ao redor dos cartões de um grupo.
    pub group_pad: f32,
    /// Espaço abaixo da última linha do cartão.
    pub card_footer_h: f32,
    /// Vão entre o cabeçalho e a primeira linha, usado para ancorar as arestas numa coluna.
    pub row_top_offset: f32,
    /// Quantidade de colunas da grade que abriga os cartões de `Enum`.
    pub enum_columns: usize,
    /// Espaço horizontal entre cartões de `Enum` vizinhos.
    pub enum_gap_x: f32,
    /// Espaço vertical entre a última tabela e a primeira linha de cartões de `Enum`.
    pub enum_base_gap: f32,
    /// Folga mantida entre uma aresta roteada e os cartões que ela contorna.
    pub route_gap: f32,
    /// Raio máximo dos cantos arredondados do caminho de uma aresta.
    pub corner_radius: f32,
}
