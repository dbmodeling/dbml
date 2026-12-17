//! Área livre para a tabela nova (#230/#251); mesmos casos de `packages/canvas-web/test/view-defaults.test.ts`.

use super::*;

const CARD: Size = Size { w: 260., h: 104. };

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn at(p: Pos) -> Rect {
    rect(p.x, p.y, CARD.w, CARD.h)
}

fn inside(r: &Rect, v: &Rect) -> bool {
    r.x >= v.x && r.y >= v.y && r.x + r.w <= v.x + v.w && r.y + r.h <= v.y + v.h
}

#[test]
fn ponto_desejado_livre_fica_onde_esta() {
    let p = find_free_spot(Pos { x: 0., y: 0. }, CARD, &[], None);
    assert_eq!(p, Pos { x: 0., y: 0. });
}

#[test]
fn desvia_de_uma_tabela_no_ponto_desejado() {
    let table = rect(0., 0., 260., 140.);
    let p = find_free_spot(Pos { x: 10., y: 10. }, CARD, &[table], None);
    assert!(!at(p).intersects(&table));
}

#[test]
fn desvia_da_legenda_e_do_minimapa_dentro_da_vista() {
    let visible = rect(0., 0., 1200., 700.);
    let legend = rect(900., 400., 300., 300.);
    let minimap = rect(300., 250., 600., 400.);
    let p = find_free_spot(
        Pos { x: 470., y: 290. },
        CARD,
        &[legend, minimap],
        Some(visible),
    );
    assert!(!at(p).intersects(&legend));
    assert!(!at(p).intersects(&minimap));
    assert!(inside(&at(p), &visible));
}

#[test]
fn painel_no_centro_da_vista_empurra_para_o_lado_livre() {
    let visible = rect(0., 0., 1200., 700.);
    let panel = rect(300., 150., 600., 400.);
    let p = find_free_spot(Pos { x: 470., y: 290. }, CARD, &[panel], Some(visible));
    assert!(!at(p).intersects(&panel));
    assert!(inside(&at(p), &visible));
}

#[test]
fn sem_lugar_na_vista_aceita_ponto_livre_fora_dela() {
    let visible = rect(0., 0., 300., 200.);
    let block = rect(-40., -40., 380., 280.);
    let p = find_free_spot(Pos { x: 0., y: 0. }, CARD, &[block], Some(visible));
    assert!(!at(p).intersects(&block));
}

#[test]
fn obstaculos_fracionarios_nao_invadem_a_folga() {
    let visible = rect(0., 0., 1200., 700.);
    // `r.x - CARD.w - gap = 300.6 - 260 - 32 = 8.6` (round() daria 9.0, invadindo a folga).
    let obs_left = rect(300.6, 200.6, 260., 140.);
    let p_left = find_free_spot(Pos { x: 200., y: 200. }, CARD, &[obs_left], Some(visible));
    assert!(inside(&at(p_left), &visible));
    let clearance_left = (p_left.x + CARD.w + FREE_SPOT_GAP <= obs_left.x)
        || (p_left.x >= obs_left.x + obs_left.w + FREE_SPOT_GAP)
        || (p_left.y + CARD.h + FREE_SPOT_GAP <= obs_left.y)
        || (p_left.y >= obs_left.y + obs_left.h + FREE_SPOT_GAP);
    assert!(
        clearance_left,
        "p_left={p_left:?} invadiu a folga de {obs_left:?}"
    );

    // `r.x + r.w + gap = 10.4 + 260 + 32 = 302.4` (round() daria 302.0, invadindo a folga).
    let obs_right = rect(10.4, 10.4, 260., 140.);
    let p_right = find_free_spot(Pos { x: 250., y: 50. }, CARD, &[obs_right], Some(visible));
    assert!(inside(&at(p_right), &visible));
    let clearance_right = (p_right.x + CARD.w + FREE_SPOT_GAP <= obs_right.x)
        || (p_right.x >= obs_right.x + obs_right.w + FREE_SPOT_GAP)
        || (p_right.y + CARD.h + FREE_SPOT_GAP <= obs_right.y)
        || (p_right.y >= obs_right.y + obs_right.h + FREE_SPOT_GAP);
    assert!(
        clearance_right,
        "p_right={p_right:?} invadiu a folga de {obs_right:?}"
    );
}

#[test]
fn entradas_nao_finitas_ou_tamanho_invalido_sao_seguras() {
    let p_nan = find_free_spot(
        Pos {
            x: f32::NAN,
            y: f32::INFINITY,
        },
        CARD,
        &[],
        None,
    );
    assert_eq!(p_nan, Pos { x: 0., y: 0. });

    let p_zero = find_free_spot(
        Pos { x: 40., y: 50. },
        Size { w: 0., h: 100. },
        &[rect(0., 0., 200., 200.)],
        None,
    );
    assert_eq!(p_zero, Pos { x: 40., y: 50. });

    let p_neg = find_free_spot(
        Pos {
            x: f32::NAN,
            y: 10.,
        },
        Size { w: -10., h: 100. },
        &[],
        None,
    );
    assert_eq!(p_neg, Pos { x: 0., y: 0. });

    let nan_obs = rect(f32::NAN, 0., 100., 100.);
    let nan_vis = rect(0., 0., f32::NAN, 500.);
    let p_filtered = find_free_spot(Pos { x: 20., y: 30. }, CARD, &[nan_obs], Some(nan_vis));
    assert_eq!(p_filtered, Pos { x: 20., y: 30. });
}
