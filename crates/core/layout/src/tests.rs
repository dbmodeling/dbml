use crate::layered::layers;
use crate::routing::{blocked, curve_hits};

use super::*;

#[test]
fn relacao_desvia_de_cartao_no_caminho() {
    let livre = relation_segments(0.0, 50.0, 800.0, 50.0, &[]);
    assert_eq!(livre.len(), 1);
    let meio = Rect {
        x: 350.0,
        y: 0.0,
        w: 200.0,
        h: 120.0,
    };
    let segs = relation_segments(0.0, 50.0, 800.0, 50.0, &[meio]);
    assert!(segs.len() > 1);
    assert!(!segs.iter().any(|c| curve_hits(c, &[meio])));
    let (a, b) = (segs[0][0], segs[segs.len() - 1][3]);
    assert_eq!((a.x, a.y, b.x, b.y), (CARD_W, 50.0, 800.0, 50.0));
    assert!(segments_svg_path(&segs).starts_with("M "));
}

fn any_overlap(rects: &[Rect]) -> bool {
    (0..rects.len()).any(|i| (i + 1..rects.len()).any(|j| rects[i].intersects(&rects[j])))
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn place_without_overlap_keeps_free_positions() {
    let fixed = [rect(0., 0., 260., 100.)];
    let incoming = [rect(400., 0., 260., 100.), rect(400., 200., 260., 100.)];
    let out = place_without_overlap(&fixed, &incoming, 40.);
    assert_eq!(out, vec![Pos { x: 400., y: 0. }, Pos { x: 400., y: 200. }]);
}

#[test]
fn place_without_overlap_moves_block_beside_fixed_cards() {
    // tabelas existentes foram movidas para cima dos slots do auto-layout
    let fixed = [rect(0., 0., 260., 300.), rect(300., 50., 260., 300.)];
    let incoming = [rect(0., 0., 260., 100.), rect(364., 0., 260., 100.)];
    let out = place_without_overlap(&fixed, &incoming, 40.);
    // bloco inteiro vai para a direita, preservando o arranjo interno
    assert_eq!(out[0], Pos { x: 600., y: 0. });
    assert_eq!(out[1], Pos { x: 964., y: 0. });
}

#[test]
fn place_without_overlap_resolves_incoming_stacked_on_same_spot() {
    let incoming = [rect(0., 0., 260., 100.); 5];
    let out = place_without_overlap(&[], &incoming, 40.);
    let rects: Vec<Rect> = out.iter().map(|p| rect(p.x, p.y, 260., 100.)).collect();
    assert!(!any_overlap(&rects));
}

#[test]
fn place_without_overlap_never_overlaps_on_random_input() {
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut rnd = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n) as f32
    };
    for _ in 0..500 {
        // fixos em grade (sem sobreposição entre si), novos em posições arbitrárias
        let fixed: Vec<Rect> = (0..rnd(12) as usize)
            .map(|i| {
                rect(
                    i as f32 * 300. + rnd(30),
                    rnd(3) * 400.,
                    260.,
                    60. + rnd(300),
                )
            })
            .collect();
        let incoming: Vec<Rect> = (0..=(rnd(30) as usize))
            .map(|_| rect(rnd(2000), rnd(1200), 200. + rnd(61), 60. + rnd(400)))
            .collect();
        let out = place_without_overlap(&fixed, &incoming, 40.);
        let mut all = fixed.clone();
        all.extend(
            out.iter()
                .zip(&incoming)
                .map(|(p, r)| rect(p.x, p.y, r.w, r.h)),
        );
        let fixed_ok =
            (0..fixed.len()).all(|i| (i + 1..fixed.len()).all(|j| !fixed[i].intersects(&fixed[j])));
        if fixed_ok {
            assert!(!any_overlap(&all));
        }
    }
}

const SP: Spacing = Spacing {
    gap_x: 100.,
    gap_y: 20.,
    margin: 10.,
};
fn sz(n: usize) -> Vec<Size> {
    vec![Size { w: 50., h: 40. }; n]
}

#[test]
fn referenced_table_is_left_of_referencing() {
    // 1 referencia 0
    let p = layered(&sz(2), &[(1, 0)], &SP);
    assert!(p[0].x < p[1].x);
}

#[test]
fn chain_and_no_overlap() {
    let edges = [(1, 0), (2, 1), (3, 1)];
    let p = layered(&sz(4), &edges, &SP);
    assert!(p[0].x < p[1].x && p[1].x < p[2].x && (p[2].x - p[3].x).abs() < f32::EPSILON);
    assert!((p[2].y - p[3].y).abs() >= 40.);
}

#[test]
fn cycle_terminates() {
    let p = layered(&sz(3), &[(0, 1), (1, 2), (2, 0)], &SP);
    assert_eq!(p.len(), 3);
}

#[test]
fn route_direct_when_clear() {
    let p = route(
        Pos { x: 0., y: 0. },
        1.,
        Pos { x: 100., y: 50. },
        -1.,
        &[],
        10.,
    );
    assert_eq!(p.len(), 4);
    assert_eq!(p[1].x, 50.);
}

#[test]
fn route_goes_around_card_in_the_way() {
    // cartão entre a e b, cobrindo a linha reta
    let wall = Rect {
        x: 40.,
        y: -100.,
        w: 20.,
        h: 300.,
    };
    let p = route(
        Pos { x: 0., y: 0. },
        1.,
        Pos { x: 100., y: 0. },
        -1.,
        &[wall],
        10.,
    );
    assert!(!blocked(&p, &[wall]), "{p:?}");
    assert!(p.iter().any(|q| q.y <= -110. || q.y >= 210.), "{p:?}");
}

#[test]
fn clusters_do_not_overlap() {
    let sizes = sz(4);
    let p = clustered(
        &sizes,
        &[(1, 0), (3, 2)],
        &[vec![0, 1], vec![2, 3]],
        &SP,
        20.,
        10_000.,
    );
    let rect = |i: usize| Rect {
        x: p[i].x,
        y: p[i].y,
        w: 50.,
        h: 40.,
    };
    // bloco 2 começa depois do fim do bloco 1
    let end1 = rect(0).x.max(rect(1).x) + 50.;
    assert!(rect(2).x.min(rect(3).x) > end1, "{p:?}");
    // dentro do bloco, a ordem em camadas se mantém
    assert!(p[0].x < p[1].x && p[2].x < p[3].x);
}

#[test]
fn clusters_wrap_rows() {
    let p = clustered(&sz(2), &[], &[vec![0], vec![1]], &SP, 0., 60.);
    assert!(
        p[1].y > p[0].y,
        "segundo bloco vai para a linha de baixo: {p:?}"
    );
}

/// Cadeia FK de `n` tabelas (`i` referencia `i + 1`), como um schema real muito profundo.
fn chain(n: usize) -> (Vec<Size>, Vec<(usize, usize)>) {
    let sizes = vec![Size { w: 100., h: 40. }; n];
    let edges = (0..n - 1).map(|i| (i, i + 1)).collect();
    (sizes, edges)
}

/// Roda `f` numa thread com pilha pequena, como a do Wasm: recursão proporcional ao
/// schema estoura a pilha (e aborta o processo) em vez de passar.
fn on_small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn layers_handles_20000_table_chain_on_small_stack() {
    let layer = on_small_stack(|| {
        let (_, edges) = chain(20_000);
        layers(20_000, &edges)
    });
    assert_eq!(layer[19_999], 0);
    assert_eq!(layer[0], 19_999);
}

#[test]
fn layered_handles_20000_table_chain_on_small_stack() {
    let pos = on_small_stack(|| {
        let (sizes, edges) = chain(20_000);
        layered(&sizes, &edges, &SP)
    });
    assert_eq!(pos.len(), 20_000);
    assert!(pos[0].x > pos[19_999].x);
}

#[test]
fn layers_ignores_back_edges_of_cycles() {
    let layer = layers(3, &[(0, 1), (1, 2), (2, 0)]);
    assert_eq!(layer.iter().max(), Some(&2));
}

#[test]
fn empty_and_isolated() {
    assert_eq!(layered(&[], &[], &SP), [] as [Pos; 0]);
    let p = layered(&sz(3), &[], &SP);
    assert!(p.iter().all(|q| (q.x - 10.).abs() < f32::EPSILON)); // todos na camada 0, empilhados
}
