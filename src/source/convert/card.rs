//! The notice cards that the external tools show in place of a file: a blue-gray band with a notice
//! sign and a title, over a light gray card that says why. A card must never look like a document.
//! Each is an SVG drawing, for the backend that shows drawings. The sign is drawn with shapes,
//! never a glyph, which a font may not have. A program's name, and what the config keeps, are code
//! ([`code`]): written in a monospace font, as code looks, with no backticks.

/// The band's blue-gray, which the card's border shares.
const BAND_COLOR: &str = "#dde6f0";
/// The text's color.
const INK: &str = "#1f2a36";
/// The sign's blue, and the white of its `!`.
const SIGN_COLOR: &str = "#3b6ea5";
const SIGN_MARK: &str = "#ffffff";
/// The card's gray, under the band.
const GRAY: &str = "#ededed";
/// The fonts of code, the first found.
const MONOSPACE: &str = "Menlo, DejaVu Sans Mono, monospace";

/// A page's width, its margin, the band's height, the sign's size, and the sizes of its title and
/// its text, in pixels.
const WIDTH: usize = 720;
const MARGIN: usize = 32;
const BAND: usize = 72;
const SIGN: usize = 40;
const TITLE_SIZE: usize = 26;
const TEXT_SIZE: usize = 20;
/// The distance between the lines of a paragraph, and the space between paragraphs.
const LINE: usize = 30;
const GAP: usize = 12;

/// How wide a character is, on average, in thousandths of its font's size: of a sans-serif font
/// (the system's measured 0.4), of a bold one, and of a monospace one, each with room to spare.
const PLAIN: usize = 500;
const BOLD: usize = 650;
const MONO: usize = 600;

/// A tile's width and height, the sign's size on it, and the largest and smallest size of its text.
const TILE_WIDTH: usize = 640;
const TILE_HEIGHT: usize = 360;
const TILE_SIGN: usize = 120;
const TILE_MOST: usize = 52;
const TILE_LEAST: usize = 24;

/// A piece of a card's text: words, or code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Run {
    text: String,
    code: bool,
}

/// `text` in the card's own font.
pub(super) fn words(text: impl Into<String>) -> Run {
    Run { text: text.into(), code: false }
}

/// `text` as code, in a monospace font: a program's name, a path, what the config keeps.
pub(super) fn code(text: impl Into<String>) -> Run {
    Run { text: text.into(), code: true }
}

/// A character of a card's text, and whether it is code's.
type Glyph = (char, bool);

/// A card as a page: `title` in the band, then `paragraphs` on the gray, each wrapped to fit.
pub(super) fn page(title: &[Run], paragraphs: &[Vec<Run>]) -> Vec<u8> {
    let room = WIDTH - 2 * MARGIN;
    let mut texts = String::new();
    let mut y = BAND.saturating_add(MARGIN).saturating_add(TEXT_SIZE);
    for (at, paragraph) in paragraphs.iter().enumerate() {
        if at > 0 {
            y = y.saturating_add(GAP);
        }
        for line in wrapped(&glyphs(paragraph), room, TEXT_SIZE, PLAIN) {
            texts.push_str(&format!("<text x=\"{MARGIN}\" y=\"{y}\">{}</text>", spans(&line)));
            y = y.saturating_add(LINE);
        }
    }
    let height = y.saturating_sub(LINE).saturating_add(MARGIN);
    let title_x = MARGIN + SIGN + 16;
    let title = cut(&glyphs(title), WIDTH - MARGIN - title_x, TITLE_SIZE, BOLD);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{height}\">\
         <rect width=\"{WIDTH}\" height=\"{height}\" fill=\"{BAND_COLOR}\"/>\
         <rect x=\"4\" y=\"{BAND}\" width=\"{inner}\" height=\"{below}\" fill=\"{GRAY}\"/>\
         {sign}\
         <text x=\"{title_x}\" y=\"{title_y}\" font-family=\"sans-serif\" font-size=\"{TITLE_SIZE}\" font-weight=\"bold\" fill=\"{INK}\">{title}</text>\
         <g font-family=\"sans-serif\" font-size=\"{TEXT_SIZE}\" fill=\"{INK}\">{texts}</g></svg>",
        inner = WIDTH - 8,
        below = height.saturating_sub(BAND).saturating_sub(4),
        sign = sign(MARGIN, (BAND - SIGN) / 2, SIGN),
        title_y = BAND / 2 + TITLE_SIZE * 35 / 100,
        title = spans(&title),
    )
    .into_bytes()
}

/// A card as a list's tile, which shows less, larger: the band alone, its sign over its `title`.
pub(super) fn tile(title: &[Run]) -> Vec<u8> {
    let room = TILE_WIDTH - 2 * MARGIN;
    let title = glyphs(title);
    // The largest size at which it fits, within its bounds; cut where even the least is too wide.
    let wide = units(&title, BOLD).max(1);
    let size = (room * 1000 / wide).clamp(TILE_LEAST, TILE_MOST);
    let title = cut(&title, room, size, BOLD);
    let sign_top = 56;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{TILE_WIDTH}\" height=\"{TILE_HEIGHT}\">\
         <rect width=\"{TILE_WIDTH}\" height=\"{TILE_HEIGHT}\" fill=\"{BAND_COLOR}\"/>{sign}\
         <text x=\"{middle}\" y=\"{y}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{size}\" font-weight=\"bold\" fill=\"{INK}\">{title}</text></svg>",
        middle = TILE_WIDTH / 2,
        y = sign_top + TILE_SIGN + 36 + size,
        sign = sign((TILE_WIDTH - TILE_SIGN) / 2, sign_top, TILE_SIGN),
        title = spans(&title),
    )
    .into_bytes()
}

/// A notice sign `size` wide, its top at `y` and its left at `x`: a blue circle with a white `!`.
fn sign(x: usize, y: usize, size: usize) -> String {
    let (x, y, size) = (x as f32, y as f32, size as f32);
    let (middle, centre, radius) = (x + size / 2.0, y + size / 2.0, size / 2.0);
    let (bar, dot) = (size * 0.12, size * 0.075);
    format!(
        "<circle cx=\"{middle:.1}\" cy=\"{centre:.1}\" r=\"{radius:.1}\" fill=\"{SIGN_COLOR}\"/>\
         <rect x=\"{bar_x:.1}\" y=\"{bar_y:.1}\" width=\"{bar:.1}\" height=\"{bar_height:.1}\" rx=\"{half:.1}\" fill=\"{SIGN_MARK}\"/>\
         <circle cx=\"{middle:.1}\" cy=\"{dot_y:.1}\" r=\"{dot:.1}\" fill=\"{SIGN_MARK}\"/>",
        bar_x = middle - bar / 2.0,
        bar_y = y + size * 0.2,
        bar_height = size * 0.42,
        half = bar / 2.0,
        dot_y = y + size * 0.76,
    )
}

/// `runs` as characters, each marked as code's or not.
fn glyphs(runs: &[Run]) -> Vec<Glyph> {
    runs.iter().flat_map(|run| run.text.chars().map(move |c| (c, run.code))).collect()
}

/// How wide `glyphs` are, in thousandths of the font's size: code at [`MONO`], the rest at `plain`.
fn units(glyphs: &[Glyph], plain: usize) -> usize {
    glyphs.iter().fold(0usize, |sum, (_, code)| sum.saturating_add(if *code { MONO } else { plain }))
}

/// `glyphs` cut into lines that fit `room` pixels at `size`, each character as wide as [`units`]
/// says, between its words where it can; a word longer than a line is cut where the line ends.
fn wrapped(glyphs: &[Glyph], room: usize, size: usize, plain: usize) -> Vec<Vec<Glyph>> {
    let most = room.saturating_mul(1000) / size.max(1);
    let fits = |line: &[Glyph]| units(line, plain) <= most;
    let mut lines = Vec::new();
    let mut line: Vec<Glyph> = Vec::new();
    for word in glyphs.split(|(c, _)| c.is_whitespace()).filter(|word| !word.is_empty()) {
        let mut word = word.to_vec();
        // The space between two words is code's where both sides of it are.
        let space = (' ', line.last().is_some_and(|(_, code)| *code) && word.first().is_some_and(|(_, code)| *code));
        let mut joined = line.clone();
        joined.push(space);
        joined.extend_from_slice(&word);
        if !line.is_empty() && fits(&joined) {
            line = joined;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        while !fits(&word) {
            let mut end = word.len().saturating_sub(1);
            while end > 1 && !fits(word.get(..end).unwrap_or_default()) {
                end -= 1;
            }
            let rest = word.split_off(end.max(1));
            lines.push(word);
            word = rest;
        }
        line = word;
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// `glyphs` within `room` pixels at `size`: whole, or their start and a `…`.
fn cut(glyphs: &[Glyph], room: usize, size: usize, plain: usize) -> Vec<Glyph> {
    let most = room.saturating_mul(1000) / size.max(1);
    if units(glyphs, plain) <= most {
        return glyphs.to_vec();
    }
    let mut kept = glyphs.to_vec();
    while !kept.is_empty() && units(&kept, plain).saturating_add(plain) > most {
        kept.pop();
    }
    kept.push(('…', false));
    kept
}

/// `glyphs` as SVG's text: code's characters in a `tspan` of a monospace font, each run escaped.
fn spans(glyphs: &[Glyph]) -> String {
    let mut out = String::new();
    for run in glyphs.chunk_by(|a, b| a.1 == b.1) {
        let text: String = run.iter().map(|(c, _)| *c).collect();
        match run.first().is_some_and(|(_, code)| *code) {
            true => out.push_str(&format!("<tspan font-family=\"{MONOSPACE}\">{}</tspan>", escaped(&text))),
            false => out.push_str(&escaped(&text)),
        }
    }
    out
}

/// `text` as SVG's text may hold it: its markup characters escaped, and the characters that XML
/// doesn't allow left out.
fn escaped(text: &str) -> String {
    let allowed = |c: &char| !c.is_control() || matches!(c, '\t' | '\n' | '\r');
    text.chars().filter(allowed).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Vec<Glyph>]) -> Vec<String> {
        lines.iter().map(|line| line.iter().map(|(c, _)| *c).collect()).collect()
    }

    /// A paragraph wraps between its words within its room, a word longer than a line is cut, and
    /// nothing is lost. Code is measured at its own width, wider than words: the same characters as
    /// code take more lines.
    #[test]
    fn a_paragraph_wraps_within_its_room_and_code_at_its_own_width() {
        // 70 pixels at 20: 3,500 thousandths, 7 characters of words, 5 of code.
        assert_eq!(text(&wrapped(&glyphs(&[words("one two three")]), 70, 20, PLAIN)), ["one two", "three"]);
        assert_eq!(text(&wrapped(&glyphs(&[code("one two three")]), 70, 20, PLAIN)), ["one", "two", "three"]);
        assert_eq!(text(&wrapped(&glyphs(&[words("abcdefghij xy")]), 40, 20, PLAIN)), ["abcd", "efgh", "ij", "xy"]);
        assert_eq!(text(&wrapped(&[], 70, 20, PLAIN)), [""]);
        let paragraph = [words("This is a Graphviz file. clv can show it by running "), code("dot"), words(", an external program.")];
        let lines = wrapped(&glyphs(&paragraph), WIDTH - 2 * MARGIN, TEXT_SIZE, PLAIN);
        assert!(lines.iter().all(|line| units(line, PLAIN) * TEXT_SIZE <= (WIDTH - 2 * MARGIN) * 1000), "{:?}", text(&lines));
        assert_eq!(text(&lines).join(" "), "This is a Graphviz file. clv can show it by running dot, an external program.");
    }

    /// Code is written in a monospace font, with no backticks, and the words around it as they are.
    #[test]
    fn code_is_a_monospace_span() {
        let line = spans(&glyphs(&[words("by running "), code("dot"), words(", an")]));
        assert_eq!(line, format!("by running <tspan font-family=\"{MONOSPACE}\">dot</tspan>, an"));
        let page = String::from_utf8(page(&[code("dot"), words(" is not approved yet")], &[vec![code("approve-tools = [\"graphviz\"]")]])).unwrap();
        assert!(page.contains(&format!("<tspan font-family=\"{MONOSPACE}\">approve-tools = [&quot;graphviz&quot;]</tspan>")), "{page}");
        assert!(!page.contains('`'), "no backticks");
    }

    /// What a card says is escaped, and what XML can't hold is left out, so a name from the config
    /// can't break the drawing; a long title is cut.
    #[test]
    fn a_cards_text_is_escaped_and_its_title_cut() {
        assert_eq!(escaped("a<b>&\"c\u{1}"), "a&lt;b&gt;&amp;&quot;c");
        let long = "x".repeat(200);
        let page = String::from_utf8(page(&[code(long.clone())], &[vec![words(long.clone())]])).unwrap();
        assert!(page.contains("x</tspan>…") && !page.contains(&long), "the title cut, the text wrapped");
        let tile = String::from_utf8(tile(&[code(long)])).unwrap();
        assert!(tile.contains('…') && tile.contains(&format!("font-size=\"{TILE_LEAST}\"")), "{tile}");
    }
}
