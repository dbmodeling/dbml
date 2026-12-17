//! Pure geometry and hit-testing helpers for the diagram canvas.

/// Returns `true` if point `p` (in world coordinates) lies within `tolerance` pixels
/// of any segment in `pts`.
#[must_use]
pub fn point_hits_polyline(p: (f32, f32), pts: &[layout::Pos], tolerance: f32) -> bool {
    let tol_sq = tolerance * tolerance;
    pts.windows(2).any(|w| {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = dx * dx + dy * dy;
        let t = if l2 < 0.001 {
            0.0
        } else {
            ((p.0 - a.x) * dx + (p.1 - a.y) * dy) / l2
        }
        .clamp(0.0, 1.0);
        let (cx, cy) = (a.x + t * dx, a.y + t * dy);
        let dist_sq = (p.0 - cx).powi(2) + (p.1 - cy).powi(2);
        dist_sq <= tol_sq
    })
}

/// Testa a curva cúbica por segmentos em coordenadas de mundo.
pub fn point_hits_curve(p: (f32, f32), curve: &[layout::Pos; 4], tolerance: f32) -> bool {
    let mut points = Vec::with_capacity(65);
    for i in 0..=64 {
        let t = i as f32 / 64.0;
        let u = 1.0 - t;
        let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        points.push(layout::Pos {
            x: curve.iter().zip(weights).map(|(p, w)| p.x * w).sum(),
            y: curve.iter().zip(weights).map(|(p, w)| p.y * w).sum(),
        });
    }
    point_hits_polyline(p, &points, tolerance)
}

/// Retângulo que envolve todos os `rects` (`(x0, y0, x1, y1)` em mundo); `None` sem cartões.
#[must_use]
pub fn world_bounds(rects: impl IntoIterator<Item = layout::Rect>) -> Option<(f32, f32, f32, f32)> {
    rects.into_iter().fold(None, |acc, r| {
        let (x1, y1) = (r.x + r.w, r.y + r.h);
        Some(acc.map_or(
            (r.x, r.y, x1, y1),
            |(a0, b0, a1, b1): (f32, f32, f32, f32)| {
                (a0.min(r.x), b0.min(r.y), a1.max(x1), b1.max(y1))
            },
        ))
    })
}

/// Minimap dimensions in screen pixels (shared with `packages/canvas-web/src/minimap.ts`).
pub const MINIMAP_W: f32 = 210.0;
/// Minimap height in screen pixels.
pub const MINIMAP_H: f32 = 136.0;
/// Inner padding inside the minimap frame.
pub const MINIMAP_PAD: f32 = 10.0;
/// Distância do minimapa até a base do canvas (acima da ilha de zoom).
pub const MINIMAP_BOTTOM_PX: f32 = 56.0;
/// Distância (px) da Legenda e do Minimapa até a borda direita do canvas.
pub const OVERLAY_RIGHT_PX: f32 = 12.0;
/// Largura da Legenda (px).
pub const LEGEND_W_PX: f32 = 256.0;
/// Altura da Legenda aberta (px): cabeçalho de 30, seis linhas de 28 e 6 de respiro em cima e embaixo.
pub const LEGEND_H_PX: f32 = 210.0;
/// Base da Legenda (px) com o minimapa visível: fica logo acima dele.
pub const LEGEND_BOTTOM_ABOVE_MINIMAP_PX: f32 = 202.0;

/// Base da Legenda (px): acima do minimapa quando ele está visível, senão acima da ilha de zoom.
#[must_use]
pub fn legend_bottom_px(minimap_visible: bool) -> f32 {
    if minimap_visible {
        LEGEND_BOTTOM_ABOVE_MINIMAP_PX
    } else {
        MINIMAP_BOTTOM_PX
    }
}

/// Sem escolha do usuário, o minimapa só abre em diagramas grandes (#251).
#[must_use]
pub fn minimap_open_by_default(table_count: usize) -> bool {
    table_count >= crate::constants::MINIMAP_AUTO_MIN_TABLES
}

/// Retângulos (px do canvas) da Legenda e do Minimapa abertos, no canto inferior direito.
#[must_use]
pub fn overlay_screen_rects(
    canvas: (f32, f32),
    legend_open: bool,
    minimap_visible: bool,
) -> Vec<layout::Rect> {
    let (w, h) = canvas;
    if w <= 0. || h <= 0. {
        return Vec::new();
    }
    let mut out = Vec::new();
    if minimap_visible {
        out.push(layout::Rect {
            x: w - OVERLAY_RIGHT_PX - MINIMAP_W,
            y: h - MINIMAP_BOTTOM_PX - MINIMAP_H,
            w: MINIMAP_W,
            h: MINIMAP_H,
        });
    }
    if legend_open {
        out.push(layout::Rect {
            x: w - OVERLAY_RIGHT_PX - LEGEND_W_PX,
            y: h - legend_bottom_px(minimap_visible) - LEGEND_H_PX,
            w: LEGEND_W_PX,
            h: LEGEND_H_PX,
        });
    }
    out
}

/// Lugar da tabela nova (#230/#251): perto de `desired`, fora dos cartões (`obstacles`, mundo) e dos
/// painéis flutuantes (`overlays`, px do canvas), de preferência dentro da parte visível.
#[must_use]
pub fn new_card_spot(
    canvas: (f32, f32),
    pan: (f32, f32),
    zoom: f32,
    desired: layout::Pos,
    size: layout::Size,
    obstacles: &[layout::Rect],
    overlays: &[layout::Rect],
) -> layout::Pos {
    let to_world = |r: &layout::Rect| layout::Rect {
        x: (r.x - pan.0) / zoom,
        y: (r.y - pan.1) / zoom,
        w: r.w / zoom,
        h: r.h / zoom,
    };
    let all: Vec<layout::Rect> = obstacles
        .iter()
        .copied()
        .chain(overlays.iter().map(to_world))
        .collect();
    let visible = (canvas.0 > 0. && canvas.1 > 0.).then(|| {
        to_world(&layout::Rect {
            x: 0.,
            y: 0.,
            w: canvas.0,
            h: canvas.1,
        })
    });
    layout::find_free_spot(desired, size, &all, visible)
}

/// Affine transform mapping diagram world coordinates to minimap-local pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapTransform {
    /// Uniform scale factor from world units to minimap pixels.
    pub scale: f32,
    /// Horizontal pixel offset applied after scaling.
    pub offset_x: f32,
    /// Vertical pixel offset applied after scaling.
    pub offset_y: f32,
}

impl MinimapTransform {
    /// Fits the world rectangle `(min_x..=max_x, min_y..=max_y)` inside `map_w x map_h`
    /// with `pad` pixels of margin on each side, preserving aspect ratio and centering.
    #[must_use]
    pub fn compute(
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
        map_w: f32,
        map_h: f32,
        pad: f32,
    ) -> Self {
        let inner_w = (map_w - 2.0 * pad).max(1.0);
        let inner_h = (map_h - 2.0 * pad).max(1.0);
        let world_w = (max_x - min_x).max(1.0);
        let world_h = (max_y - min_y).max(1.0);
        let scale = (inner_w / world_w).min(inner_h / world_h);
        let offset_x = pad + (inner_w - world_w * scale) * 0.5 - min_x * scale;
        let offset_y = pad + (inner_h - world_h * scale) * 0.5 - min_y * scale;
        Self {
            scale,
            offset_x,
            offset_y,
        }
    }

    /// Projects a world coordinate into minimap-local pixels.
    #[must_use]
    pub fn world_to_map(self, wx: f32, wy: f32) -> (f32, f32) {
        (
            wx * self.scale + self.offset_x,
            wy * self.scale + self.offset_y,
        )
    }

    /// Unprojects a minimap-local pixel back into world coordinates.
    #[must_use]
    pub fn map_to_world(self, mx: f32, my: f32) -> (f32, f32) {
        (
            (mx - self.offset_x) / self.scale,
            (my - self.offset_y) / self.scale,
        )
    }

    /// Computes the camera `pan` that centers the viewport (`viewport_w x viewport_h`) at `zoom`
    /// on the world point corresponding to minimap-local `(mx, my)`.
    #[must_use]
    pub fn pan_for_map_point(
        self,
        mx: f32,
        my: f32,
        zoom: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> (f32, f32) {
        let (wx, wy) = self.map_to_world(mx, my);
        (viewport_w * 0.5 - wx * zoom, viewport_h * 0.5 - wy * zoom)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MinimapTransform, minimap_open_by_default, new_card_spot, overlay_screen_rects,
        point_hits_curve, point_hits_polyline, world_bounds,
    };
    use layout::Pos;

    #[test]
    fn minimapa_fecha_em_diagrama_pequeno_e_abre_em_grande() {
        // o exemplo tem 8 tabelas
        assert!(!minimap_open_by_default(8));
        assert!(!minimap_open_by_default(
            crate::constants::MINIMAP_AUTO_MIN_TABLES - 1
        ));
        assert!(minimap_open_by_default(
            crate::constants::MINIMAP_AUTO_MIN_TABLES
        ));
    }

    #[test]
    fn paineis_fechados_nao_cobrem_nada_e_abertos_ficam_no_canto() {
        assert_eq!(overlay_screen_rects((1200., 700.), false, false), vec![]);
        assert_eq!(overlay_screen_rects((0., 0.), true, true), vec![]);
        assert_eq!(overlay_screen_rects((0., 700.), true, true), vec![]);
        assert_eq!(overlay_screen_rects((1200., 0.), true, true), vec![]);
        assert_eq!(overlay_screen_rects((-10., 700.), true, true), vec![]);
        let rects = overlay_screen_rects((1200., 700.), true, true);
        assert_eq!(rects.len(), 2);
        for r in &rects {
            assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= 1200. && r.y + r.h <= 700.);
        }
        // a Legenda fica acima do minimapa
        assert!(rects[1].y + rects[1].h <= rects[0].y);
    }

    #[test]
    fn tabela_nova_nao_nasce_embaixo_da_legenda() {
        let canvas = (1200., 700.);
        let size = layout::Size {
            w: layout::CARD_W,
            h: layout::card_h(2),
        };
        // a Legenda (cortada por um canvas baixo) cobre o ponto desejado
        let legend = layout::Rect {
            x: 400.,
            y: 200.,
            w: 500.,
            h: 400.,
        };
        let desired = Pos { x: 470., y: 290. };
        let p = new_card_spot(canvas, (0., 0.), 1., desired, size, &[], &[legend]);
        let card = layout::Rect {
            x: p.x,
            y: p.y,
            w: size.w,
            h: size.h,
        };
        assert!(!card.intersects(&legend), "{p:?}");
        assert!(p.x >= 0. && p.y >= 0. && p.x + size.w <= 1200. && p.y + size.h <= 700.);
    }

    #[test]
    fn tabela_nova_respeita_zoom_e_pan_ao_converter_os_paineis() {
        let size = layout::Size { w: 260., h: 100. };
        // vista em zoom 2 com pan: o painel cobre o ponto desejado no mundo
        let panel = layout::Rect {
            x: 200.,
            y: 200.,
            w: 400.,
            h: 400.,
        };
        let desired = Pos { x: 0., y: 0. };
        let p = new_card_spot(
            (1000., 1000.),
            (200., 200.),
            2.,
            desired,
            size,
            &[],
            &[panel],
        );
        let world_panel = layout::Rect {
            x: 0.,
            y: 0.,
            w: 200.,
            h: 200.,
        };
        let card = layout::Rect {
            x: p.x,
            y: p.y,
            w: size.w,
            h: size.h,
        };
        assert!(!card.intersects(&world_panel), "{p:?}");
    }

    #[test]
    fn world_bounds_covers_every_rect_and_is_none_when_empty() {
        assert_eq!(world_bounds(std::iter::empty()), None);
        let r = |x, y, w, h| layout::Rect { x, y, w, h };
        assert_eq!(
            world_bounds([r(0., 0., 10., 10.), r(-5., 20., 10., 30.)]),
            Some((-5., 0., 10., 50.))
        );
    }

    #[test]
    fn hits_horizontal_and_vertical_segments() {
        let pts = [
            Pos { x: 0.0, y: 0.0 },
            Pos { x: 50.0, y: 0.0 },
            Pos { x: 50.0, y: 50.0 },
        ];
        assert!(point_hits_polyline((25.0, 4.0), &pts, 5.0));
        assert!(point_hits_polyline((53.0, 30.0), &pts, 5.0));
        assert!(!point_hits_polyline((25.0, 10.0), &pts, 5.0));
    }

    #[test]
    fn hits_curve_and_misses_point_away_from_it() {
        let curve = diagram_export::relation_curve(0.0, 0.0, 400.0, 100.0);
        assert!(point_hits_curve((330.0, 50.0), &curve, 1.0));
        assert!(!point_hits_curve((330.0, 70.0), &curve, 1.0));
    }

    #[test]
    fn handles_degenerate_zero_length_segment() {
        let pts = [Pos { x: 10.0, y: 10.0 }, Pos { x: 10.0, y: 10.0 }];
        assert!(point_hits_polyline((12.0, 12.0), &pts, 4.0));
        assert!(!point_hits_polyline((20.0, 20.0), &pts, 4.0));
    }

    #[test]
    fn minimap_transform_roundtrips_world_and_centers_camera_pan() {
        let xf = MinimapTransform::compute(-200.0, 100.0, 1000.0, 700.0, 210.0, 136.0, 10.0);
        let (mx, my) = xf.world_to_map(400.0, 400.0);
        // World center (400, 400) maps to minimap center (105, 68)
        assert!((mx - 105.0).abs() < 1e-3, "{mx}");
        assert!((my - 68.0).abs() < 1e-3, "{my}");

        let (wx, wy) = xf.map_to_world(mx, my);
        assert!((wx - 400.0).abs() < 1e-3);
        assert!((wy - 400.0).abs() < 1e-3);

        let (pan_x, pan_y) = xf.pan_for_map_point(mx, my, 1.5, 1200.0, 800.0);
        assert!((pan_x - (600.0 - 400.0 * 1.5)).abs() < 1e-3);
        assert!((pan_y - (400.0 - 400.0 * 1.5)).abs() < 1e-3);
    }
}
