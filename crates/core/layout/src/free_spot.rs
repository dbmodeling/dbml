//! Área livre para um cartão novo (#230/#251), espelhada em
//! `packages/canvas-web/src/view-defaults.ts::findFreeSpot`.

use crate::{Pos, Rect, Size};

/// Folga (unidades do mundo) entre o cartão novo e os obstáculos.
pub const FREE_SPOT_GAP: f32 = 32.0;
/// Anéis de candidatos testados em volta do ponto desejado quando a vista não tem lugar.
pub const FREE_SPOT_MAX_RING: i32 = 12;

/// Posição de fallback quando `desired` contém coordenadas não finitas.
const DEFAULT_DESIRED: Pos = Pos { x: 0.0, y: 0.0 };

fn pos_is_finite(p: Pos) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

fn rect_is_finite(r: &Rect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()
}

/// Ponto livre mais próximo de `desired` para um cartão de `size`, sem encostar (com
/// [`FREE_SPOT_GAP`]) em nenhum obstáculo (cartões, blocos e painéis flutuantes já convertidos
/// para o mundo).
///
/// Com `visible`, prefere o ponto livre mais perto inteiro dentro da parte visível (candidatos
/// encostados nas bordas dos obstáculos e da vista); sem nenhum, procura em anéis de passos do
/// tamanho do cartão em volta de `desired`. Sem nenhum livre, devolve `desired`.
#[must_use]
pub fn find_free_spot(desired: Pos, size: Size, obstacles: &[Rect], visible: Option<Rect>) -> Pos {
    let desired = if pos_is_finite(desired) {
        desired
    } else {
        DEFAULT_DESIRED
    };
    if !size.w.is_finite() || !size.h.is_finite() || size.w <= 0.0 || size.h <= 0.0 {
        return desired;
    }
    let valid_obstacles: Vec<Rect> = obstacles.iter().copied().filter(rect_is_finite).collect();
    let visible = visible.filter(rect_is_finite);
    let gap = FREE_SPOT_GAP;
    let free = |x: f32, y: f32| {
        !valid_obstacles.iter().any(|r| {
            x < r.x + r.w + gap
                && x + size.w + gap > r.x
                && y < r.y + r.h + gap
                && y + size.h + gap > r.y
        })
    };
    if let Some(v) = visible
        && let Some(p) = nearest_visible_spot(desired, size, &valid_obstacles, v, &free)
    {
        return p;
    }
    if free(desired.x, desired.y) {
        return desired;
    }
    let (step_x, step_y) = (size.w + gap, size.h + gap);
    for ring in 1..=FREE_SPOT_MAX_RING {
        for dy in -ring..=ring {
            for dx in -ring..=ring {
                if dx.abs() != ring && dy.abs() != ring {
                    continue;
                }
                let x = (desired.x + dx as f32 * step_x).round();
                let y = (desired.y + dy as f32 * step_y).round();
                if free(x, y) {
                    return Pos { x, y };
                }
            }
        }
    }
    desired
}

fn nearest_visible_spot(
    desired: Pos,
    size: Size,
    obstacles: &[Rect],
    v: Rect,
    free: &impl Fn(f32, f32) -> bool,
) -> Option<Pos> {
    let gap = FREE_SPOT_GAP;
    let near: Vec<&Rect> = obstacles
        .iter()
        .filter(|r| {
            r.x - gap < v.x + v.w
                && r.x + r.w + gap > v.x
                && r.y - gap < v.y + v.h
                && r.y + r.h + gap > v.y
        })
        .collect();
    let xs: Vec<f32> = [desired.x.round(), v.x.ceil(), (v.x + v.w - size.w).floor()]
        .into_iter()
        .chain(
            near.iter()
                .flat_map(|r| [(r.x - size.w - gap).floor(), (r.x + r.w + gap).ceil()]),
        )
        .filter(|x| *x >= v.x && x + size.w <= v.x + v.w)
        .collect();
    let ys: Vec<f32> = [desired.y.round(), v.y.ceil(), (v.y + v.h - size.h).floor()]
        .into_iter()
        .chain(
            near.iter()
                .flat_map(|r| [(r.y - size.h - gap).floor(), (r.y + r.h + gap).ceil()]),
        )
        .filter(|y| *y >= v.y && y + size.h <= v.y + v.h)
        .collect();
    let mut best: Option<(f32, Pos)> = None;
    for &x in &xs {
        for &y in &ys {
            let dist = (x - desired.x).powi(2) + (y - desired.y).powi(2);
            if best.is_none_or(|(d, _)| dist < d) && free(x, y) {
                best = Some((dist, Pos { x, y }));
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
#[path = "free_spot_tests.rs"]
mod tests;
