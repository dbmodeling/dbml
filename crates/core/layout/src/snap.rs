//! Smart alignment guides and optional grid snap during active card drags.

use crate::Rect;

/// Default grid snap increment in world pixels.
pub const GRID_SNAP_STEP: f32 = 16.0;
/// Default smart-guide alignment threshold in world pixels.
pub const SMART_GUIDE_THRESHOLD: f32 = 6.0;
const MATCH_EPSILON: f32 = 0.01;

/// Orientation of a temporary smart-guide line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAxis {
    /// Vertical line (`x = coord`, spanning `y = start..end`).
    Vertical,
    /// Horizontal line (`y = coord`, spanning `x = start..end`).
    Horizontal,
}

/// Temporary alignment guide segment in world coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapGuide {
    /// Orientation of the guide line.
    pub axis: GuideAxis,
    /// Fixed X (for [`GuideAxis::Vertical`]) or Y (for [`GuideAxis::Horizontal`]) coordinate.
    pub coord: f32,
    /// Start coordinate along the perpendicular axis.
    pub start: f32,
    /// End coordinate along the perpendicular axis.
    pub end: f32,
}

/// Configuration for [`snap_rect`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapOptions {
    /// Whether smart alignment guides against `others` are active.
    pub smart_guides: bool,
    /// Whether grid snapping is active when no smart guide snaps on an axis.
    pub grid_snap: bool,
    /// Grid increment in world pixels (defaults to [`GRID_SNAP_STEP`]).
    pub grid_step: f32,
    /// Smart-guide capture distance in world pixels (defaults to [`SMART_GUIDE_THRESHOLD`]).
    pub threshold: f32,
}

impl Default for SnapOptions {
    fn default() -> Self {
        Self {
            smart_guides: true,
            grid_snap: false,
            grid_step: GRID_SNAP_STEP,
            threshold: SMART_GUIDE_THRESHOLD,
        }
    }
}

/// Result of snapping a dragged rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapResult {
    /// Snapped left coordinate of the moving rectangle.
    pub x: f32,
    /// Snapped top coordinate of the moving rectangle.
    pub y: f32,
    /// Active guide segments to render while dragging.
    pub guides: Vec<SnapGuide>,
}

/// Snaps `moving` against `others` (edges and centers within `opts.threshold`) and/or a grid of
/// `opts.grid_step`.
///
/// Smart guides take precedence per axis over grid snap so cards align cleanly to neighbors without
/// fighting the grid.
#[must_use]
pub fn snap_rect(moving: Rect, others: &[Rect], opts: SnapOptions) -> SnapResult {
    if !rect_is_finite(moving) {
        return SnapResult {
            x: moving.x,
            y: moving.y,
            guides: Vec::new(),
        };
    }
    let finite_others: Vec<Rect> = others
        .iter()
        .copied()
        .filter(|r| rect_is_finite(*r))
        .collect();
    let mut guides = Vec::new();

    let (x, x_snapped) = snap_axis_x(moving, &finite_others, opts);
    let (y, y_snapped) = snap_axis_y(moving, &finite_others, opts);

    let snapped = Rect { x, y, ..moving };
    if x_snapped {
        collect_vertical_guides(snapped, &finite_others, &mut guides);
    }
    if y_snapped {
        collect_horizontal_guides(snapped, &finite_others, &mut guides);
    }

    SnapResult { x, y, guides }
}

fn rect_is_finite(r: Rect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()
}

fn anchors(origin: f32, size: f32) -> [f32; 3] {
    [origin, origin + size * 0.5, origin + size]
}

fn find_best_delta(
    moving_anchors: [f32; 3],
    target_anchors: impl Iterator<Item = [f32; 3]>,
    threshold: f32,
) -> Option<f32> {
    let mut best: Option<f32> = None;
    for t_anchors in target_anchors {
        for ma in moving_anchors {
            for ta in t_anchors {
                let d = ta - ma;
                if d.abs() <= threshold && best.is_none_or(|b| d.abs() < b.abs()) {
                    best = Some(d);
                }
            }
        }
    }
    best
}

fn snap_to_grid(v: f32, step: f32) -> f32 {
    (v / step).round() * step
}

fn snap_axis_x(moving: Rect, others: &[Rect], opts: SnapOptions) -> (f32, bool) {
    if opts.smart_guides && opts.threshold.is_finite() && opts.threshold > 0.0 {
        let ma = anchors(moving.x, moving.w);
        if let Some(dx) =
            find_best_delta(ma, others.iter().map(|o| anchors(o.x, o.w)), opts.threshold)
        {
            return (moving.x + dx, true);
        }
    }
    if opts.grid_snap && opts.grid_step.is_finite() && opts.grid_step > 0.0 {
        return (snap_to_grid(moving.x, opts.grid_step), false);
    }
    (moving.x, false)
}

fn snap_axis_y(moving: Rect, others: &[Rect], opts: SnapOptions) -> (f32, bool) {
    if opts.smart_guides && opts.threshold.is_finite() && opts.threshold > 0.0 {
        let ma = anchors(moving.y, moving.h);
        if let Some(dy) =
            find_best_delta(ma, others.iter().map(|o| anchors(o.y, o.h)), opts.threshold)
        {
            return (moving.y + dy, true);
        }
    }
    if opts.grid_snap && opts.grid_step.is_finite() && opts.grid_step > 0.0 {
        return (snap_to_grid(moving.y, opts.grid_step), false);
    }
    (moving.y, false)
}

fn push_or_extend_guide(
    guides: &mut Vec<SnapGuide>,
    axis: GuideAxis,
    coord: f32,
    start: f32,
    end: f32,
) {
    if let Some(existing) = guides
        .iter_mut()
        .find(|g| g.axis == axis && (g.coord - coord).abs() <= MATCH_EPSILON)
    {
        existing.start = existing.start.min(start);
        existing.end = existing.end.max(end);
    } else {
        guides.push(SnapGuide {
            axis,
            coord,
            start,
            end,
        });
    }
}

fn collect_vertical_guides(snapped: Rect, others: &[Rect], guides: &mut Vec<SnapGuide>) {
    let ma = anchors(snapped.x, snapped.w);
    let m_top = snapped.y;
    let m_bottom = snapped.y + snapped.h;
    for o in others {
        for ta in anchors(o.x, o.w) {
            if ma.iter().any(|&a| (a - ta).abs() <= MATCH_EPSILON) {
                push_or_extend_guide(
                    guides,
                    GuideAxis::Vertical,
                    ta,
                    m_top.min(o.y),
                    m_bottom.max(o.y + o.h),
                );
            }
        }
    }
}

fn collect_horizontal_guides(snapped: Rect, others: &[Rect], guides: &mut Vec<SnapGuide>) {
    let ma = anchors(snapped.y, snapped.h);
    let m_left = snapped.x;
    let m_right = snapped.x + snapped.w;
    for o in others {
        for ta in anchors(o.y, o.h) {
            if ma.iter().any(|&a| (a - ta).abs() <= MATCH_EPSILON) {
                push_or_extend_guide(
                    guides,
                    GuideAxis::Horizontal,
                    ta,
                    m_left.min(o.x),
                    m_right.max(o.x + o.w),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn snaps_edges_and_centers_within_threshold_and_emits_guides() {
        let other = rect(100.0, 200.0, 200.0, 100.0);
        // Left edge within 4px, top edge within 5px
        let res = snap_rect(
            rect(104.0, 195.0, 180.0, 80.0),
            &[other],
            SnapOptions::default(),
        );
        assert_eq!((res.x, res.y), (100.0, 200.0));
        assert_eq!(res.guides.len(), 2);
        assert!(res.guides.contains(&SnapGuide {
            axis: GuideAxis::Vertical,
            coord: 100.0,
            start: 200.0,
            end: 300.0,
        }));
        assert!(res.guides.contains(&SnapGuide {
            axis: GuideAxis::Horizontal,
            coord: 200.0,
            start: 100.0,
            end: 300.0,
        }));

        // Center alignment: other center_x = 200, moving w = 100 -> x = 150
        let centered = snap_rect(
            rect(153.0, 400.0, 100.0, 60.0),
            &[other],
            SnapOptions::default(),
        );
        assert_eq!(centered.x, 150.0);
        assert_eq!(centered.y, 400.0);
        assert_eq!(centered.guides.len(), 1);
        assert_eq!(centered.guides[0].axis, GuideAxis::Vertical);
        assert_eq!(centered.guides[0].coord, 200.0);
    }

    #[test]
    fn grid_snap_applies_when_smart_guide_does_not_capture_axis() {
        let other = rect(500.0, 500.0, 200.0, 100.0);
        let opts = SnapOptions {
            smart_guides: true,
            grid_snap: true,
            grid_step: 16.0,
            threshold: 6.0,
        };
        let res = snap_rect(rect(23.0, 39.0, 200.0, 100.0), &[other], opts);
        assert_eq!((res.x, res.y), (16.0, 32.0));
        assert_eq!(res.guides, Vec::new());

        // Smart guide wins on X while grid snap still applies on Y (same-width aligns left/center/right)
        let mixed = snap_rect(rect(503.0, 39.0, 180.0, 100.0), &[other], opts);
        assert_eq!((mixed.x, mixed.y), (500.0, 32.0));
        assert_eq!(mixed.guides.len(), 1);
        assert_eq!(mixed.guides[0].axis, GuideAxis::Vertical);
    }

    #[test]
    fn bypass_disables_both_smart_guides_and_grid_snap() {
        let other = rect(100.0, 100.0, 200.0, 100.0);
        let bypass = SnapOptions {
            smart_guides: false,
            grid_snap: false,
            ..SnapOptions::default()
        };
        let res = snap_rect(rect(103.0, 102.0, 200.0, 100.0), &[other], bypass);
        assert_eq!((res.x, res.y), (103.0, 102.0));
        assert_eq!(res.guides, Vec::new());
    }

    #[test]
    fn non_finite_options_and_coords_never_produce_nan() {
        let other = rect(500.0, 500.0, 200.0, 100.0);
        let inf_opts = SnapOptions {
            smart_guides: true,
            grid_snap: true,
            grid_step: f32::INFINITY,
            threshold: f32::INFINITY,
        };
        let res = snap_rect(rect(23.0, 39.0, 200.0, 100.0), &[other], inf_opts);
        assert_eq!((res.x, res.y), (23.0, 39.0));
        assert_eq!(res.guides, Vec::new());

        let nan_res = snap_rect(
            rect(f32::NAN, 10.0, 200.0, 100.0),
            &[other],
            SnapOptions::default(),
        );
        assert!(nan_res.x.is_nan());
        assert_eq!(nan_res.guides, Vec::new());
    }
}
