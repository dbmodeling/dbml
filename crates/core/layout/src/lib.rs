#![forbid(unsafe_code)]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
#![deny(missing_docs)]
//! Deterministic layered auto-layout (simplified Sugiyama) and orthogonal edge routing.

mod arrange;
mod collapse;
mod collapse_layout;
mod free_spot;
mod layered;
mod routing;
mod snap;

pub use arrange::{Arrange, COPY_OFFSET, DISTRIBUTE_MIN, arrange, copy_offset};
pub use collapse::{
    GROUP_BLOCK_H, GROUP_BLOCK_W, LinkKind, NodeId, RefId, VisibleGraph, VisibleLink, VisibleNode,
    visible_graph,
};
pub use collapse_layout::{
    CollapsedClusters, clustered_collapsed, compute_diagram_positions_collapsed,
    translate_collapsed_group, translate_group,
};
pub use free_spot::{FREE_SPOT_GAP, FREE_SPOT_MAX_RING, find_free_spot};
pub use layered::{clustered, compute_diagram_positions, layered};
pub use routing::{
    place_without_overlap, relation_curve, relation_segments, route, route_lineage_edge,
    segments_svg_path,
};
pub use snap::{
    GRID_SNAP_STEP, GuideAxis, SMART_GUIDE_THRESHOLD, SnapGuide, SnapOptions, SnapResult, snap_rect,
};

/// Default table card width in world pixels.
pub const CARD_W: f32 = 260.0;
/// Table card header height in world pixels.
pub const HEADER_H: f32 = 44.0;
/// Single column row height in world pixels.
pub const ROW_H: f32 = 30.0;
/// Inner padding around grouped table cards in world pixels.
pub const GROUP_PAD: f32 = 32.0;

/// Canonical 8-color palette for tables and groups (matches `crates/app/src/glass.rs`).
pub const TABLE_COLORS: &[&str] = &[
    "#589aed", // Blue
    "#00b1ba", // Cyan
    "#4eb068", // Green
    "#8ea432", // Lime
    "#c09000", // Amber
    "#df784e", // Orange
    "#d771a4", // Pink
    "#9f85e5", // Violet
];

/// Computes the height of a table card with `cols` columns in world pixels.
#[must_use]
pub fn card_h(cols: usize) -> f32 {
    HEADER_H + ROW_H * cols as f32 + 8.0
}

/// 2D bounding box dimensions in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    /// Width in logical pixels.
    pub w: f32,
    /// Height in logical pixels.
    pub h: f32,
}

/// 2D position in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pos {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}

/// Spacing parameters for layered layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spacing {
    /// Horizontal gap between adjacent layers.
    pub gap_x: f32,
    /// Vertical gap between nodes in the same layer.
    pub gap_y: f32,
    /// Outer margin around the layout.
    pub margin: f32,
}

/// Axis-aligned rectangle used as an obstacle during orthogonal edge routing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Left edge X coordinate.
    pub x: f32,
    /// Top edge Y coordinate.
    pub y: f32,
    /// Rectangle width.
    pub w: f32,
    /// Rectangle height.
    pub h: f32,
}

impl Rect {
    pub(crate) fn hit_h(&self, y: f32, x0: f32, x1: f32) -> bool {
        let (lo, hi) = (x0.min(x1), x0.max(x1));
        y > self.y && y < self.y + self.h && hi > self.x && lo < self.x + self.w
    }
    pub(crate) fn hit_v(&self, x: f32, y0: f32, y1: f32) -> bool {
        let (lo, hi) = (y0.min(y1), y0.max(y1));
        x > self.x && x < self.x + self.w && hi > self.y && lo < self.y + self.h
    }
}

impl Rect {
    /// Returns `true` when the two rectangles share interior area (touching edges do not count).
    #[must_use]
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

#[cfg(test)]
mod tests;
