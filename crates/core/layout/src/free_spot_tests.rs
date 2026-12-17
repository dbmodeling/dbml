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
