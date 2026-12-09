//! The cards that the external tools show in place of a file: an amber band with a warning sign and
//! a title, over a light gray card that says why. A card must never look like a document. Each is
//! an SVG drawing, for the backend that shows drawings. The sign is a path, never a glyph, which a
//! font may not have.

/// The band's amber, which the card's border shares.
const AMBER: &str = "#f2a900";
/// The text's color, and the sign's.
const INK: &str = "#1f1f1f";
/// The card's gray, under the band.
const GRAY: &str = "#ededed";

/// A page's width, its margin, the band's height, and the sizes of its title and its text, in pixels.
const WIDTH: usize = 720;
const MARGIN: usize = 32;
const BAND: usize = 72;
const SIGN: usize = 40;
const TITLE_SIZE: usize = 26;
const TEXT_SIZE: usize = 20;
/// The distance between the lines of a paragraph, and the space between paragraphs.
const LINE: usize = 30;
const GAP: usize = 12;
/// The most characters on a line of the text, and of the title. A character of a sans-serif font is
/// at most 0.5 of its size wide on average, and a bold one 0.65: the system's font measured 0.4.
const COLUMNS: usize = (WIDTH - 2 * MARGIN) * 10 / (TEXT_SIZE * 5);
const TITLE_COLUMNS: usize = (WIDTH - 2 * MARGIN - SIGN - 16) * 100 / (TITLE_SIZE * 65);

/// A tile's width and height, the sign's size on it, and the largest and smallest size of its text.
const TILE_WIDTH: usize = 640;
const TILE_HEIGHT: usize = 360;
const TILE_SIGN: usize = 128;
const TILE_MOST: usize = 52;
const TILE_LEAST: usize = 24;

/// A card as a page: `title` in the band, then `paragraphs` on the gray, each wrapped to fit.
pub(super) fn page(title: &str, paragraphs: &[String]) -> Vec<u8> {
    let wrapped: Vec<Vec<String>> = paragraphs.iter().map(|paragraph| wrapped(paragraph, COLUMNS)).collect();
    let mut texts = String::new();
    let mut y = BAND.saturating_add(MARGIN).saturating_add(TEXT_SIZE);
    for (at, lines) in wrapped.iter().enumerate() {
        if at > 0 {
            y = y.saturating_add(GAP);
        }
        for line in lines {
            texts.push_str(&format!("<text x=\"{MARGIN}\" y=\"{y}\">{}</text>", escaped(line)));
            y = y.saturating_add(LINE);
        }
    }
    let height = y.saturating_sub(LINE).saturating_add(MARGIN);
    let sign_top = BAND.saturating_sub(SIGN * 87 / 100) / 2;
    let title_x = MARGIN.saturating_add(SIGN).saturating_add(16);
    let title_y = BAND / 2 + TITLE_SIZE * 35 / 100;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{height}\">\
         <rect width=\"{WIDTH}\" height=\"{height}\" fill=\"{AMBER}\"/>\
         <rect x=\"4\" y=\"{BAND}\" width=\"{inner}\" height=\"{below}\" fill=\"{GRAY}\"/>\
         {sign}\
         <text x=\"{title_x}\" y=\"{title_y}\" font-family=\"sans-serif\" font-size=\"{TITLE_SIZE}\" font-weight=\"bold\" fill=\"{INK}\">{title}</text>\
         <g font-family=\"sans-serif\" font-size=\"{TEXT_SIZE}\" fill=\"{INK}\">{texts}</g></svg>",
        inner = WIDTH - 8,
        below = height.saturating_sub(BAND).saturating_sub(4),
        sign = sign(MARGIN, sign_top, SIGN),
        title = escaped(&cut(title, TITLE_COLUMNS)),
    )
    .into_bytes()
}

/// A card as a list's tile, which shows less, larger: the band alone, its sign over its `title`.
pub(super) fn tile(title: &str) -> Vec<u8> {
    let room = TILE_WIDTH - 2 * MARGIN;
    let chars = title.chars().count().max(1);
    let size = (room * 100 / chars.saturating_mul(65)).clamp(TILE_LEAST, TILE_MOST);
    let title = cut(title, room * 100 / (size * 65));
    let sign_top = 56;
    let y = sign_top + TILE_SIGN * 87 / 100 + 40 + size;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{TILE_WIDTH}\" height=\"{TILE_HEIGHT}\">\
         <rect width=\"{TILE_WIDTH}\" height=\"{TILE_HEIGHT}\" fill=\"{AMBER}\"/>{sign}\
         <text x=\"{middle}\" y=\"{y}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{size}\" font-weight=\"bold\" fill=\"{INK}\">{title}</text></svg>",
        middle = TILE_WIDTH / 2,
        sign = sign((TILE_WIDTH - TILE_SIGN) / 2, sign_top, TILE_SIGN),
        title = escaped(&title),
    )
    .into_bytes()
}

/// A warning sign `size` wide, its top at `y` and its left at `x`: a dark triangle with its corners
/// rounded, and an amber `!` in it.
fn sign(x: usize, y: usize, size: usize) -> String {
    let (x, y, size) = (x as f32, y as f32, size as f32);
    let height = size * 0.87;
    let middle = x + size / 2.0;
    let (bar, dot) = (size * 0.1, size * 0.065);
    format!(
        "<path d=\"M{middle:.1},{y:.1} L{right:.1},{bottom:.1} L{x:.1},{bottom:.1} Z\" fill=\"{INK}\" stroke=\"{INK}\" stroke-width=\"{round:.1}\" stroke-linejoin=\"round\"/>\
         <rect x=\"{bar_x:.1}\" y=\"{bar_y:.1}\" width=\"{bar:.1}\" height=\"{bar_height:.1}\" rx=\"{half:.1}\" fill=\"{AMBER}\"/>\
         <circle cx=\"{middle:.1}\" cy=\"{dot_y:.1}\" r=\"{dot:.1}\" fill=\"{AMBER}\"/>",
        right = x + size,
        bottom = y + height,
        round = size * 0.1,
        bar_x = middle - bar / 2.0,
        bar_y = y + height * 0.32,
        bar_height = height * 0.38,
        half = bar / 2.0,
        dot_y = y + height * 0.82,
    )
}

/// `text` cut into lines of at most `columns` characters, between its words where it can; a word
/// longer than a line is cut where the line ends.
fn wrapped(text: &str, columns: usize) -> Vec<String> {
    let columns = columns.max(1);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        let had = line.chars().count();
        if had > 0 && had.saturating_add(1).saturating_add(word.len()) > columns {
            lines.push(std::mem::take(&mut line));
        }
        while word.len() > columns.saturating_sub(line.chars().count()) && line.is_empty() {
            let rest = word.split_off(columns);
            lines.push(word.into_iter().collect());
            word = rest;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.extend(word);
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// `text` in at most `columns` characters: whole, or its start and a `…`.
fn cut(text: &str, columns: usize) -> String {
    match text.chars().count() <= columns {
        true => text.to_owned(),
        false => text.chars().take(columns.saturating_sub(1)).chain(['…']).collect(),
    }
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

    /// A paragraph wraps between its words within the columns, a word longer than a line is cut, and
    /// nothing is lost.
    #[test]
    fn a_paragraph_wraps_within_its_columns() {
        assert_eq!(wrapped("one two three", 7), ["one two", "three"]);
        assert_eq!(wrapped("abcdefghij xy", 4), ["abcd", "efgh", "ij", "xy"]);
        assert_eq!(wrapped("", 10), [""]);
        let text = "This is a Graphviz file. clv can show it by running dot, an external program.";
        let lines = wrapped(text, COLUMNS);
        assert!(lines.iter().all(|line| line.chars().count() <= COLUMNS), "{lines:?}");
        assert_eq!(lines.join(" "), text);
    }

    /// What a card says is escaped, and what XML can't hold is left out, so a name from the config
    /// can't break the drawing; a long title is cut.
    #[test]
    fn a_cards_text_is_escaped_and_its_title_cut() {
        assert_eq!(escaped("a<b>&\"c\u{1}"), "a&lt;b&gt;&amp;&quot;c");
        let long = "x".repeat(200);
        let page = String::from_utf8(page(&long, std::slice::from_ref(&long))).unwrap();
        assert!(page.contains(&format!("{}…", "x".repeat(TITLE_COLUMNS - 1))), "the title cut");
        assert!(page.contains(&"x".repeat(COLUMNS)) && !page.contains(&"x".repeat(COLUMNS + 1)), "and the text wrapped");
        let tile = String::from_utf8(tile(&long)).unwrap();
        assert!(tile.contains('…') && tile.contains(&format!("font-size=\"{TILE_LEAST}\"")), "{tile}");
    }
}
