//! SVG palette, selection state, Lucide glyphs and the shared card/icon/escape helpers.

use layout::HEADER_H;
use std::fmt::Write as _;

/// Colours used by [`to_svg`](super::to_svg), following the canvas palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// Opaque canvas background.
    pub background: String,
    /// Card fill.
    pub card: String,
    /// Card border.
    pub edge: String,
    /// Soft divider inside cards.
    pub edge_soft: String,
    /// Primary text.
    pub text: String,
    /// Secondary text.
    pub text_muted: String,
    /// Tertiary text, including column types.
    pub text_faint: String,
    /// PK or selection highlight.
    pub accent: String,
    /// FK glyph.
    pub link: String,
    /// Relation stroke.
    pub relation: String,
    /// Dotted canvas grid.
    pub grid: String,
    /// Dark-mode group and shadow treatment.
    pub dark: bool,
}

impl Theme {
    /// Dark palette.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            background: "#0a0b0c".into(),
            card: "#17181b".into(),
            edge: "rgba(255,255,255,0.122)".into(),
            edge_soft: "rgba(255,255,255,0.071)".into(),
            text: "#ececee".into(),
            text_muted: "#a3a5ab".into(),
            text_faint: "#858890".into(),
            accent: "#e56731".into(),
            link: "#589aed".into(),
            relation: "rgba(220,225,235,0.322)".into(),
            grid: "rgba(255,255,255,0.086)".into(),
            dark: true,
        }
    }

    /// Light palette.
    #[must_use]
    pub fn light() -> Self {
        Self {
            background: "#fbfbfa".into(),
            card: "#ffffff".into(),
            edge: "rgba(20,20,30,0.122)".into(),
            edge_soft: "rgba(20,20,30,0.078)".into(),
            text: "#17181b".into(),
            text_muted: "#55585f".into(),
            text_faint: "#6b6e75".into(),
            accent: "#e56731".into(),
            link: "#589aed".into(),
            relation: "rgba(30,30,40,0.302)".into(),
            grid: "rgba(0,0,0,0.122)".into(),
            dark: false,
        }
    }
}

type RelationSelection<'a> = ((&'a str, &'a str), (&'a str, &'a str));

/// Visual selection of the canvas at the time of export.
#[derive(Default)]
pub struct Selection<'a> {
    /// Qualified table names highlighted in the canvas.
    pub tables: &'a [String],
    /// Name of the selected enum.
    pub enum_name: Option<&'a str>,
    /// Selected relationship as two (qualified table name, column name) endpoints.
    pub relation: Option<RelationSelection<'a>>,
}

pub(super) const FONT: &str = "Geist, sans-serif";
pub(super) const MONO: &str = "Geist Mono, monospace";

// The canvas uses these same Lucide glyphs through gpui-kit-assets.
pub(super) const TABLE: &str =
    "<path d=\"M3 9h18M9 3v18\"/><rect x=\"3\" y=\"3\" width=\"18\" height=\"18\" rx=\"2\"/>";
pub(super) const KEY: &str = "<path d=\"M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4z\"/><circle cx=\"16.5\" cy=\"7.5\" r=\".5\"/>";
pub(super) const LINK: &str = "<path d=\"M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71\"/>";
pub(super) const LAYERS: &str = "<path d=\"M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83zM2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17\"/>";
pub(super) const LIST: &str = "<path d=\"M3 5h.01M3 12h.01M3 19h.01M8 5h13M8 12h13M8 19h13\"/>";
pub(super) const DOT: &str = "<circle cx=\"12\" cy=\"12\" r=\"1\"/>";

/// Appends a Lucide glyph (24-unit grid) scaled to `size` at `(x, y)`.
pub(super) fn icon(out: &mut String, shape: &str, color: &str, x: f32, y: f32, size: f32) {
    let _ = writeln!(
        out,
        "    <g transform=\"translate({x} {y}) scale({})\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{shape}</g>",
        size / 24.0
    );
}

/// Escapes text for SVG element content and attribute values.
pub(super) fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Normalises a `#rrggbb` colour, accepting it with or without the leading `#`.
pub(super) fn hex(s: &str) -> Option<String> {
    let digits = s.trim().trim_start_matches('#');
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("#{digits}"))
}

/// Opens a card group (`<g>`) with its frame and header divider; the caller closes it.
pub(super) fn card(
    out: &mut String,
    theme: &Theme,
    (x, y): (f32, f32),
    width: f32,
    height: f32,
    active: bool,
    is_enum: bool,
) {
    let _ = writeln!(out, "  <g transform=\"translate({x} {y})\">");
    let edge = if active {
        let _ = writeln!(
            out,
            "    <rect width=\"{width}\" height=\"{height}\" rx=\"12\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"0.18\" stroke-width=\"6\"/>",
            theme.accent
        );
        &theme.accent
    } else if is_enum {
        &theme.edge
    } else {
        &theme.edge_soft
    };
    let _ = writeln!(
        out,
        "    <rect width=\"{width}\" height=\"{height}\" rx=\"12\" fill=\"{}\" stroke=\"{edge}\" filter=\"url(#card-shadow)\"/><path d=\"M0 {HEADER_H}H{width}\" stroke=\"{}\"/>",
        theme.card, theme.edge_soft
    );
}
