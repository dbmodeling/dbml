//! Posicionamento sem sobreposição e roteamento ortogonal/curvo de relações.

use std::fmt::Write as _;

use crate::{CARD_W, Pos, Rect};

/// Places `incoming` cards so that none overlaps a `fixed` card or another incoming card.
///
/// `fixed` cards never move. `incoming` carries each new card at its preferred position (usually
/// the auto-layout slot). When every preferred position is free the result is unchanged. If any
/// incoming card collides with a fixed one, the whole incoming block is translated to the right of
/// the fixed bounding box (keeping its internal arrangement); any remaining collision is resolved
/// by pushing the card down. Returns the final position of each incoming card, in input order.
#[must_use]
pub fn place_without_overlap(fixed: &[Rect], incoming: &[Rect], gap: f32) -> Vec<Pos> {
    let mut placed: Vec<Rect> = incoming.to_vec();
    let collides = placed.iter().any(|r| fixed.iter().any(|f| f.intersects(r)));
    if collides {
        let fixed_right = fixed.iter().map(|f| f.x + f.w).fold(f32::MIN, f32::max);
        let fixed_top = fixed.iter().map(|f| f.y).fold(f32::MAX, f32::min);
        let block_left = placed.iter().map(|r| r.x).fold(f32::MAX, f32::min);
        let block_top = placed.iter().map(|r| r.y).fold(f32::MAX, f32::min);
        let (dx, dy) = (fixed_right + gap - block_left, fixed_top - block_top);
        for r in &mut placed {
            r.x += dx;
            r.y += dy;
        }
    }
    // Guarantee pass: each bump moves the card strictly below one obstacle, so it terminates.
    for i in 0..placed.len() {
        loop {
            let cur = placed[i];
            let Some(bottom) = fixed
                .iter()
                .chain(&placed[..i])
                .filter(|o| o.intersects(&cur))
                .map(|o| o.y + o.h)
                .reduce(f32::max)
            else {
                break;
            };
            placed[i].y = bottom + gap;
        }
    }
    placed.iter().map(|r| Pos { x: r.x, y: r.y }).collect()
}

pub(crate) fn blocked(path: &[Pos], obstacles: &[Rect]) -> bool {
    path.windows(2).any(|s| {
        let (p, q) = (s[0], s[1]);
        obstacles.iter().any(|r| {
            if (p.y - q.y).abs() < 0.01 {
                r.hit_h(p.y, p.x, q.x)
            } else {
                r.hit_v(p.x, p.y, q.y)
            }
        })
    })
}

fn length(path: &[Pos]) -> f32 {
    path.windows(2)
        .map(|s| (s[0].x - s[1].x).abs() + (s[0].y - s[1].y).abs())
        .sum()
}

/// Computes an orthogonal lineage route between two table/column anchor rectangles (D10).
///
/// Chooses exit/entry sides based on horizontal center positions and routes orthogonally around
/// `obstacles` using [`route`].
#[must_use]
pub fn route_lineage_edge(
    from_rect: Rect,
    from_y: f32,
    to_rect: Rect,
    to_y: f32,
    obstacles: &[Rect],
    gap: f32,
) -> (Pos, f32, Pos, f32, Vec<Pos>) {
    let from_cx = from_rect.x + from_rect.w * 0.5;
    let to_cx = to_rect.x + to_rect.w * 0.5;
    let (sa, sb, ax, bx) = if from_cx <= to_cx {
        (1.0_f32, -1.0_f32, from_rect.x + from_rect.w, to_rect.x)
    } else {
        (-1.0_f32, 1.0_f32, from_rect.x, to_rect.x + to_rect.w)
    };
    let a = Pos { x: ax, y: from_y };
    let b = Pos { x: bx, y: to_y };
    let pts = route(a, sa, b, sb, obstacles, gap);
    (a, sa, b, sb, pts)
}

/// Computes an orthogonal route from `a` (exiting side `sa`: `+1.0` right, `-1.0` left)
/// to `b` (entering side `sb`), avoiding `obstacles`.
#[must_use]
pub fn route(a: Pos, sa: f32, b: Pos, sb: f32, obstacles: &[Rect], gap: f32) -> Vec<Pos> {
    let facing = (sa > 0. && sb < 0. && a.x < b.x) || (sa < 0. && sb > 0. && a.x > b.x);
    let mx = if facing {
        f32::midpoint(a.x, b.x)
    } else if sa > 0. {
        a.x.max(b.x) + gap
    } else {
        a.x.min(b.x) - gap
    };
    let simple = vec![a, Pos { x: mx, y: a.y }, Pos { x: mx, y: b.y }, b];
    if !blocked(&simple, obstacles) {
        return simple;
    }
    let (x1, x2) = (a.x + sa * gap, b.x + sb * gap);
    let (lo, hi) = (x1.min(x2), x1.max(x2));
    let mut ys = vec![a.y, b.y];
    for r in obstacles.iter().filter(|r| r.x < hi && r.x + r.w > lo) {
        ys.push(r.y - gap);
        ys.push(r.y + r.h + gap);
    }
    ys.into_iter()
        .map(|cy| {
            vec![
                a,
                Pos { x: x1, y: a.y },
                Pos { x: x1, y: cy },
                Pos { x: x2, y: cy },
                Pos { x: x2, y: b.y },
                b,
            ]
        })
        .filter(|p| !blocked(p, obstacles))
        .min_by(|p, q| length(p).total_cmp(&length(q)))
        .unwrap_or(simple)
}

/// Curva cúbica entre as portas de duas tabelas, em coordenadas de mundo.
#[must_use]
pub fn relation_curve(ax: f32, ay: f32, bx: f32, by: f32) -> [Pos; 4] {
    // controle = metade do vão (mín. 50): relação longa sai horizontal e faz "S", não diagonal
    let bend = |gap: f32| (gap.abs() / 2.0).max(50.0);
    let (x1, x2, d1, d2) = if bx >= ax + CARD_W {
        let d = bend(bx - ax - CARD_W);
        (ax + CARD_W, bx, d, -d)
    } else if bx + CARD_W <= ax {
        let d = bend(ax - bx - CARD_W);
        (ax, bx + CARD_W, -d, d)
    } else {
        (ax, bx, -70.0, -70.0)
    };
    let by = if (x1 - x2).abs() < 0.001 && (ay - by).abs() < 0.001 {
        by + 8.0
    } else {
        by
    };
    [
        Pos { x: x1, y: ay },
        Pos { x: x1 + d1, y: ay },
        Pos { x: x2 + d2, y: by },
        Pos { x: x2, y: by },
    ]
}

/// Trechos cúbicos de uma relação automática: a curva de [`relation_curve`] quando ela não cruza
/// nenhum cartão de `obstacles` (as outras tabelas); senão a rota ortogonal de [`route`],
/// que desvia dos cartões, com cantos arredondados.
#[must_use]
pub fn relation_segments(ax: f32, ay: f32, bx: f32, by: f32, obstacles: &[Rect]) -> Vec<[Pos; 4]> {
    let curve = relation_curve(ax, ay, bx, by);
    if !curve_hits(&curve, obstacles) {
        return vec![curve];
    }
    let [a, c1, c2, b] = curve;
    let (sa, sb) = ((c1.x - a.x).signum(), (c2.x - b.x).signum());
    rounded_segments(&route(a, sa, b, sb, obstacles, 24.0), 12.0)
}

pub(crate) fn curve_hits(c: &[Pos; 4], obstacles: &[Rect]) -> bool {
    (1..48).any(|i| {
        let t = i as f32 / 48.0;
        let u = 1.0 - t;
        let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        let x = w0 * c[0].x + w1 * c[1].x + w2 * c[2].x + w3 * c[3].x;
        let y = w0 * c[0].y + w1 * c[1].y + w2 * c[2].y + w3 * c[3].y;
        // folga de 4: a linha raspando a borda também conta como "por baixo"
        obstacles
            .iter()
            .any(|r| x > r.x - 4.0 && x < r.x + r.w + 4.0 && y > r.y - 4.0 && y < r.y + r.h + 4.0)
    })
}

/// Polilinha ortogonal → trechos cúbicos: retas e cantos de raio `r` (quadrática elevada a cúbica).
fn rounded_segments(pts: &[Pos], r: f32) -> Vec<[Pos; 4]> {
    let lerp = |p: Pos, q: Pos, k: f32| Pos {
        x: p.x + (q.x - p.x) * k,
        y: p.y + (q.y - p.y) * k,
    };
    let dist = |p: Pos, q: Pos| (q.x - p.x).hypot(q.y - p.y);
    let line = |p, q| [p, lerp(p, q, 1.0 / 3.0), lerp(p, q, 2.0 / 3.0), q];
    let mut out = Vec::new();
    let Some(&first) = pts.first() else {
        return out;
    };
    let mut cur = first;
    for w in pts.windows(3) {
        let (p, c, n) = (w[0], w[1], w[2]);
        let k = r.min(dist(p, c) / 2.0).min(dist(c, n) / 2.0);
        if k < 0.5 {
            continue;
        }
        let s = lerp(c, p, k / dist(p, c));
        let e = lerp(c, n, k / dist(c, n));
        if dist(cur, s) > 0.01 {
            out.push(line(cur, s));
        }
        out.push([s, lerp(s, c, 2.0 / 3.0), lerp(e, c, 2.0 / 3.0), e]);
        cur = e;
    }
    if let Some(&last) = pts.last()
        && (dist(cur, last) > 0.01 || out.is_empty())
    {
        out.push(line(cur, last));
    }
    out
}

/// Caminho SVG (`M … C …`) dos trechos de [`relation_segments`].
#[must_use]
pub fn segments_svg_path(segs: &[[Pos; 4]]) -> String {
    let mut d = String::new();
    if let Some(f) = segs.first() {
        let _ = write!(d, "M {:.2} {:.2}", f[0].x, f[0].y);
    }
    for [_, c1, c2, e] in segs {
        let _ = write!(
            d,
            " C {:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
            c1.x, c1.y, c2.x, c2.y, e.x, e.y
        );
    }
    d
}
