//! Aligning and distributing a selection of cards, and placing pasted copies.

use crate::{Pos, Rect};

/// Distance between a card and its copy in world pixels, on both axes.
pub const COPY_OFFSET: f32 = 32.0;
/// Positions closer than this are the same spot.
const SAME_SPOT: f32 = 1.0;
/// Cards needed for [`Arrange::DistributeX`] / [`Arrange::DistributeY`] to have an effect.
pub const DISTRIBUTE_MIN: usize = 3;

/// Arrangement applied to a selection, relative to its bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrange {
    /// Left edges on the leftmost one.
    Left,
    /// Centers on the same vertical line.
    CenterX,
    /// Right edges on the rightmost one.
    Right,
    /// Top edges on the topmost one.
    Top,
    /// Centers on the same horizontal line.
    CenterY,
    /// Bottom edges on the bottommost one.
    Bottom,
    /// Equal horizontal gaps; the outer cards stay.
    DistributeX,
    /// Equal vertical gaps; the outer cards stay.
    DistributeY,
}

impl Arrange {
    /// Parses the identifier used by the web clients (`left`, `center_x`, ..., `distribute_y`).
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "left" => Self::Left,
            "center_x" => Self::CenterX,
            "right" => Self::Right,
            "top" => Self::Top,
            "center_y" => Self::CenterY,
            "bottom" => Self::Bottom,
            "distribute_x" => Self::DistributeX,
            "distribute_y" => Self::DistributeY,
            _ => return None,
        })
    }
}

/// New position of each card, in input order. Cards never move on the other axis.
#[must_use]
pub fn arrange(cards: &[Rect], how: Arrange) -> Vec<Pos> {
    let min = |f: fn(&Rect) -> f32| cards.iter().map(f).fold(f32::MAX, f32::min);
    let max = |f: fn(&Rect) -> f32| cards.iter().map(f).fold(f32::MIN, f32::max);
    let (x0, x1) = (min(|r| r.x), max(|r| r.x + r.w));
    let (y0, y1) = (min(|r| r.y), max(|r| r.y + r.h));
    let same = |r: &Rect| Pos { x: r.x, y: r.y };
    let each = |f: &dyn Fn(&Rect) -> Pos| cards.iter().map(f).collect();
    match how {
        Arrange::Left => each(&|r| Pos { x: x0, ..same(r) }),
        Arrange::Right => each(&|r| Pos {
            x: x1 - r.w,
            ..same(r)
        }),
        Arrange::CenterX => each(&|r| Pos {
            x: f32::midpoint(x0, x1) - r.w / 2.0,
            ..same(r)
        }),
        Arrange::Top => each(&|r| Pos { y: y0, ..same(r) }),
        Arrange::Bottom => each(&|r| Pos {
            y: y1 - r.h,
            ..same(r)
        }),
        Arrange::CenterY => each(&|r| Pos {
            y: f32::midpoint(y0, y1) - r.h / 2.0,
            ..same(r)
        }),
        Arrange::DistributeX => {
            let spans: Vec<_> = cards.iter().map(|r| (r.x, r.w)).collect();
            cards
                .iter()
                .zip(spread(&spans))
                .map(|(r, x)| Pos { x, y: r.y })
                .collect()
        }
        Arrange::DistributeY => {
            let spans: Vec<_> = cards.iter().map(|r| (r.y, r.h)).collect();
            cards
                .iter()
                .zip(spread(&spans))
                .map(|(r, y)| Pos { x: r.x, y })
                .collect()
        }
    }
}

/// New starts of `(start, length)` spans with equal gaps; the first and the last stay.
fn spread(spans: &[(f32, f32)]) -> Vec<f32> {
    let mut out: Vec<f32> = spans.iter().map(|s| s.0).collect();
    if spans.len() < DISTRIBUTE_MIN {
        return out;
    }
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by(|&a, &b| spans[a].0.total_cmp(&spans[b].0));
    let (first, last) = (order[0], order[order.len() - 1]);
    let inner: f32 = order[..order.len() - 1].iter().map(|&i| spans[i].1).sum();
    let gap = (spans[last].0 - spans[first].0 - inner) / (spans.len() - 1) as f32;
    let mut at = spans[first].0;
    for &i in &order[..order.len() - 1] {
        out[i] = at;
        at += spans[i].1 + gap;
    }
    out
}

/// Offset for the copies of cards at `sources`: the first multiple of [`COPY_OFFSET`] that puts
/// no copy exactly on a card of `taken`, so repeated pastes cascade instead of piling up.
#[must_use]
pub fn copy_offset(sources: &[Pos], taken: &[Pos]) -> f32 {
    let mut offset = COPY_OFFSET;
    // each step can be blocked by at most every taken position once
    for _ in 0..=sources.len() * taken.len() {
        let hit = sources.iter().any(|s| {
            taken.iter().any(|t| {
                (s.x + offset - t.x).abs() < SAME_SPOT && (s.y + offset - t.y).abs() < SAME_SPOT
            })
        });
        if !hit {
            break;
        }
        offset += COPY_OFFSET;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(x: f32, y: f32, h: f32) -> Rect {
        Rect { x, y, w: 10.0, h }
    }
    const CARDS: [Rect; 3] = [r(40.0, 0.0, 10.0), r(0.0, 30.0, 20.0), r(100.0, 90.0, 30.0)];

    fn xs(how: Arrange) -> Vec<f32> {
        arrange(&CARDS, how).iter().map(|p| p.x).collect()
    }
    fn ys(how: Arrange) -> Vec<f32> {
        arrange(&CARDS, how).iter().map(|p| p.y).collect()
    }

    #[test]
    fn aligns_to_the_selection_bounds() {
        assert_eq!(xs(Arrange::Left), [0.0; 3]);
        assert_eq!(xs(Arrange::Right), [100.0; 3]);
        assert_eq!(xs(Arrange::CenterX), [50.0; 3]);
        assert_eq!(ys(Arrange::Top), [0.0; 3]);
        assert_eq!(ys(Arrange::Bottom), [110.0, 100.0, 90.0]);
        assert_eq!(ys(Arrange::CenterY), [55.0, 50.0, 45.0]);
        assert_eq!(ys(Arrange::Left), [0.0, 30.0, 90.0], "o outro eixo fica");
    }

    #[test]
    fn distributes_equal_gaps_whatever_the_input_order() {
        assert_eq!(xs(Arrange::DistributeX), [50.0, 0.0, 100.0]);
        // alturas 10 e 20 entre 0 e 90: sobra 60, dois vãos de 30
        assert_eq!(ys(Arrange::DistributeY), [0.0, 40.0, 90.0]);
    }

    #[test]
    fn distributing_two_cards_changes_nothing() {
        let two = &CARDS[..2];
        assert_eq!(
            arrange(two, Arrange::DistributeX),
            [Pos { x: 40.0, y: 0.0 }, Pos { x: 0.0, y: 30.0 }]
        );
    }

    #[test]
    fn repeated_copies_cascade() {
        let a = Pos { x: 0.0, y: 0.0 };
        assert!((copy_offset(&[a], &[a]) - COPY_OFFSET).abs() < f32::EPSILON);
        let first = Pos { x: 32.0, y: 32.0 };
        assert!((copy_offset(&[a], &[a, first]) - 64.0).abs() < f32::EPSILON);
        assert!((copy_offset(&[], &[a]) - COPY_OFFSET).abs() < f32::EPSILON);
    }

    #[test]
    fn empty_selection_is_harmless() {
        assert_eq!(arrange(&[], Arrange::DistributeX).len(), 0);
        assert_eq!(arrange(&[], Arrange::Left).len(), 0);
    }
}
