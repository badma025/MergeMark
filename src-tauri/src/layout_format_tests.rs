//! How a page's print becomes a card's text, on pages set by hand: one small
//! page to each rule, so that a rule that stops working is named by its test.
//! (`card_format_tests` holds the same rules to whole papers.)

use super::*;

/// A page to set print on. Letters are half an em wide, capitals two thirds,
/// points and brackets a quarter.
struct Sheet {
    pg: PageGlyphs,
}

const TEXT: &str = "ArialMT";

impl Sheet {
    fn new() -> Sheet {
        Sheet { pg: PageGlyphs { width: 595.0, height: 842.0, ..Default::default() } }
    }

    fn width(ch: char, size: f32) -> f32 {
        size * match ch {
            ' ' | '.' | ',' | ':' | ';' | '\'' | '’' | '|' | 'i' | 'l' | 'j' | '(' | ')' | '[' | ']' | '-' => 0.28,
            c if c.is_uppercase() => 0.66,
            _ => 0.5,
        }
    }

    /// One character with its left edge at `x`; the edge after it.
    fn glyph(&mut self, ch: char, x: f32, base: f32, size: f32) -> f32 {
        let w = Self::width(ch, size);
        let (top, foot) = match ch {
            '-' | '–' | '−' | '=' | '→' => (0.45, -0.25),
            'g' | 'p' | 'q' | 'y' | 'j' | ',' => (0.5, 0.2),
            '(' | ')' | '[' | ']' => (0.75, 0.2),
            c if c.is_uppercase() || c.is_ascii_digit() || "bdfhklt".contains(c) => (0.72, 0.0),
            _ => (0.52, 0.0),
        };
        let idx = self.pg.glyphs.len() + 1;
        self.pg.glyphs.push(Glyph {
            idx,
            ch,
            raw: ch as u32,
            font: TEXT.into(),
            italic: false,
            bold: false,
            mono: false,
            size,
            x0: x + 0.02 * size,
            x1: x + w - 0.02 * size,
            y0: base - top * size,
            y1: base + foot * size,
            ox: x,
            oy: base,
            lx0: x,
            lx1: x + w,
            angle: 0.0,
        });
        x + w
    }

    /// Text on one line, from `x`; where it ends.
    fn text(&mut self, x: f32, base: f32, size: f32, t: &str) -> f32 {
        let mut at = x;
        for ch in t.chars() {
            if ch == ' ' {
                let w = Self::width(' ', size);
                self.pg.spaces.push([base, at, at + w]);
                at += w;
            } else {
                at = self.glyph(ch, at, base, size);
            }
        }
        at
    }

    /// The same, in a face of its own.
    fn faced(&mut self, x: f32, base: f32, size: f32, font: &str, italic: bool, bold: bool, t: &str) -> f32 {
        let from = self.pg.glyphs.len();
        let end = self.text(x, base, size, t);
        for g in &mut self.pg.glyphs[from..] {
            g.font = font.into();
            g.italic = italic;
            g.bold = bold;
        }
        end
    }

    fn last(&mut self) -> &mut Glyph {
        self.pg.glyphs.last_mut().unwrap()
    }

    /// A stroke through these points.
    fn stroke(&mut self, pts: &[[f32; 2]]) {
        let b = pts.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
        if b[3] - b[1] <= 1.6 && b[2] - b[0] >= 2.0 {
            self.pg.rules.push(Rule { x0: b[0], x1: b[2], y0: b[1], y1: b[3] });
        }
        let pts = pts.iter().enumerate().map(|(i, p)| (i == 0, *p)).collect();
        self.pg.paths.push(VPath { x0: b[0], y0: b[1], x1: b[2], y1: b[3], pts, filled: false, stroked: true });
    }

    fn frame(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.stroke(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]);
    }

    fn lines(&self) -> Vec<String> {
        layout_page(&self.pg).lines.iter().map(|l| l.text.trim().to_string()).collect()
    }

    /// The text of question `n` when this is the paper's only page.
    fn question(&self, n: u32) -> String {
        let pages = layout_document(vec![self.pg.clone()]);
        let map = build_layout_map(&pages);
        let q = map.questions.iter().find(|q| q.number == n).unwrap_or_else(|| panic!("no question {n}: {:?}", self.lines()));
        question_body(&pages, q).text
    }
}

/// A question page: number in the margin, text in the column beside it.
fn asked(lines: &[&str]) -> Sheet {
    let mut s = Sheet::new();
    s.faced(50.0, 80.0, 11.0, "Arial-BoldMT", false, true, "1");
    for (i, l) in lines.iter().enumerate() {
        s.text(75.0, 80.0 + 14.0 * i as f32, 11.0, l);
    }
    let foot = 80.0 + 14.0 * lines.len() as f32 + 6.0;
    s.faced(520.0, foot, 11.0, "Arial-BoldMT", false, true, "[2]");
    s
}

// ── Lines that run on ───────────────────────────────────────────────────────

#[test]
fn a_sentence_broken_where_the_column_ends_runs_on() {
    let s = asked(&[
        "The council of a small coastal town wants to know whether visitors would use a new",
        "footpath along the harbour wall, and has asked a sample of visitors to fill in a short",
        "questionnaire about it.",
        "Give one criticism of this method.",
    ]);
    let q = s.question(1);
    assert!(q.contains("would use a new footpath along"), "{q}");
    assert!(q.contains("fill in a short questionnaire about it."), "{q}");
    // The next sentence opened a line of its own, and keeps it.
    assert!(q.contains("about it.\nGive one criticism"), "{q}");
}

#[test]
fn a_quantity_carried_to_the_next_line_stays_in_its_sentence() {
    let s = asked(&[
        "Real numbers are kept in a certain computer system in floating point form, using",
        "16 bits as shown.",
        "The number is then read back by a second system.",
    ]);
    let q = s.question(1);
    assert!(q.contains("form, using 16 bits as shown."), "{q}");
    // One set in one piece leaves more of the line above it empty.
    let s = asked(&[
        "The reaction is carried out at 657 K, and the mixture is left until it comes to equilibrium there.",
        "The mixture is then kept at the same temperature in a sealed flask of volume",
        "9.40 litres of carbon dioxide.",
    ]);
    let q = s.question(1);
    assert!(q.contains("volume 9.40 litres"), "{q}");
    // A list of years has one to a line.
    let s = asked(&[
        "The table of dates was drawn up for a class that is going to study the years after the first war.",
        "1929 The Wall Street Crash leads American banks to recall their loans to all Germany",
        "1933 Hitler becomes Chancellor",
    ]);
    let q = s.question(1);
    assert!(!q.contains("Germany 1933"), "{q}");
    // A formula under the words that lead to it stands alone.
    let s = asked(&[
        "A particle moves along a straight track, and the length of the path that it takes is x metres.",
        "Show that the length of the path that is taken satisfies the equation",
        "4x + 3 = 0",
    ]);
    let q = s.question(1);
    assert!(!q.contains("equation 4") && !q.contains("equation $4"), "{q}");
    // So does a part whose label repeats the question's number.
    let s = asked(&[
        "The diagram shows the curve and the line that meets it at the two points named A and B here.",
        "Point A lies on the curve where it is met by the line and has coordinates",
        "1 (a) (i) Find the value of the first of them.",
    ]);
    let q = s.question(1);
    assert!(!q.contains("coordinates 1 (a)"), "{q}");
}

#[test]
fn verse_and_lists_keep_their_breaks() {
    let s = asked(&[
        "Read these lines, which open a poem about a journey made by night along the coast road",
        "and say how the poet describes the sea.",
        "The tide was in, the road was dark,",
        "the harbour lights were low,",
        "and far across the water rang",
        "a bell we did not know.",
    ]);
    let q = s.question(1);
    for line in ["the road was dark,\n", "the harbour lights were low,\n", "across the water rang\n"] {
        assert!(q.contains(line), "{line:?}: {q}");
    }
}

#[test]
fn a_word_hyphenated_at_a_line_end_stays_one_word() {
    assert!(breaks_at_hyphen("The program is Voice-", "driven and runs"));
    assert!(!breaks_at_hyphen("Compare the pre-", "and post-war years"));
    assert!(!breaks_at_hyphen("The council said -", "driven by cost"));
}

// ── Signs read from what is drawn ───────────────────────────────────────────

#[test]
fn a_dash_between_two_numbers_is_a_fractions_bar() {
    let mut pg = {
        let mut s = Sheet::new();
        s.glyph('1', 215.3, 463.9, 9.0);
        s.glyph('–', 215.1, 467.9, 9.0);
        s.last().y0 = 465.6;
        s.last().y1 = 465.9;
        s.glyph('3', 215.3, 472.9, 9.0);
        s.pg
    };
    rule_dash_bars(&mut pg);
    assert_eq!((pg.rules.len(), pg.glyphs.iter().map(|g| g.ch).collect::<String>()), (1, "13".to_string()));
    // A minus sign before a number, with a line of figures over and under it,
    // is a minus.
    let mut s = Sheet::new();
    for (k, base) in [300.0, 312.0, 324.0].into_iter().enumerate() {
        s.text(100.0, base, 9.0, if k == 1 { "– 4" } else { "14" });
    }
    let before = s.pg.glyphs.len();
    rule_dash_bars(&mut s.pg);
    assert_eq!(s.pg.glyphs.len(), before);
}

#[test]
fn a_hyphen_raised_over_a_letter_is_the_bar_of_a_mean() {
    let mut s = Sheet::new();
    s.glyph('t', 200.0, 300.0, 11.0);
    s.glyph('-', 201.2, 291.0, 11.0);
    let (x0, x1) = (s.pg.glyphs[0].x0, s.pg.glyphs[0].x1);
    let bar = s.last();
    (bar.x0, bar.x1, bar.y0, bar.y1) = (x0, x1, 290.0, 291.0);
    raise_hyphen_bars(&mut s.pg.glyphs);
    assert_eq!(s.pg.glyphs[1].ch, '¯');
    // One on a line of its own print is a hyphen.
    let mut s = Sheet::new();
    s.text(200.0, 300.0, 11.0, "t");
    s.text(190.0, 290.0, 11.0, "well-known");
    raise_hyphen_bars(&mut s.pg.glyphs);
    assert!(!s.pg.glyphs.iter().any(|g| g.ch == '¯'));
}

#[test]
fn a_middle_dot_between_digits_is_a_decimal_point() {
    let mut s = Sheet::new();
    s.text(100.0, 300.0, 11.0, "2·5 metres");
    read_middle_dot_decimals(&mut s.pg.glyphs);
    assert_eq!(s.lines(), ["2.5 metres"]);
    // Of three numbers in a row it is a product.
    let mut s = Sheet::new();
    s.text(100.0, 300.0, 11.0, "2·3·5");
    read_middle_dot_decimals(&mut s.pg.glyphs);
    assert!(!s.pg.glyphs.iter().any(|g| g.ch == '.'));
    // A product's dot stands clear of its numbers.
    let mut s = Sheet::new();
    s.text(100.0, 300.0, 11.0, "2 · 5");
    read_middle_dot_decimals(&mut s.pg.glyphs);
    assert!(s.pg.glyphs.iter().any(|g| g.ch == '·'));
}

#[test]
fn an_arrow_drawn_in_an_equation_is_read() {
    let mut s = Sheet::new();
    let end = s.text(100.0, 300.0, 11.0, "CO + H");
    let y = 296.5;
    s.stroke(&[[end + 6.0, y], [end + 28.0, y]]);
    s.stroke(&[[end + 24.0, y - 2.5], [end + 28.0, y], [end + 24.0, y + 2.5]]);
    s.text(end + 34.0, 300.0, 11.0, "CHO");
    add_vector_arrows(&mut s.pg);
    let line = s.lines().join(" ");
    assert!(line.contains(r"\rightarrow"), "{line}");
}

#[test]
fn an_inequality_drawn_as_strokes_is_read() {
    let mut s = Sheet::new();
    let end = s.text(100.0, 300.0, 11.0, "x");
    s.stroke(&[[end + 10.0, 292.0], [end + 4.0, 295.0], [end + 10.0, 298.0]]);
    s.stroke(&[[end + 4.0, 300.0], [end + 10.0, 300.0]]);
    s.text(end + 14.0, 300.0, 11.0, "7");
    add_vector_inequalities(&mut s.pg);
    let line = s.lines().join(" ");
    assert!(line.contains(r"\leqslant") || line.contains(r"\le"), "{line}");
}

#[test]
fn an_empty_box_for_a_power_is_shown() {
    let mut s = Sheet::new();
    let end = s.text(100.0, 300.0, 11.0, "= 6");
    s.frame(end + 0.8, 286.5, end + 9.0, 294.7);
    add_power_boxes(&mut s.pg);
    let line = s.lines().join(" ");
    assert!(line.contains(r"6^{\square}"), "{line}");
}

#[test]
fn a_radical_under_another_code_is_known_by_its_box() {
    let mut s = Sheet::new();
    s.glyph('.', 100.0, 300.0, 10.0);
    let g = s.last();
    g.font = "MT-Symbol".into();
    (g.y0, g.y1, g.lx1) = (300.0 - 9.17, 300.0 + 0.38, 105.49);
    (g.x0, g.x1) = (100.4, 100.4 + 0.92 * 5.49);
    identify_radicals(&mut s.pg.glyphs);
    assert_eq!(s.pg.glyphs[0].ch, '√');
}

// ── Formulas ────────────────────────────────────────────────────────────────

/// A brace in pieces, as tall as from `y0` to `y1`.
fn tall_brace(s: &mut Sheet, x: f32, y0: f32, y1: f32, pieces: [char; 3]) {
    let h = (y1 - y0) / 3.0;
    for (k, ch) in pieces.into_iter().enumerate() {
        s.glyph(ch, x, y0 + h * (k + 1) as f32, 12.0);
        let g = s.last();
        (g.y0, g.y1, g.x1) = (y0 + h * k as f32 - 0.5, y0 + h * (k + 1) as f32 + 0.5, x + 4.0);
        g.font = "SymbolMT".into();
    }
}

#[test]
fn equations_joined_by_a_brace_after_them_stay_together() {
    let mut s = Sheet::new();
    s.text(182.8, 263.9, 12.0, "3x + 2y = 14");
    s.text(182.8, 281.9, 12.0, "2x – 5y = 2");
    tall_brace(&mut s, 252.0, 254.0, 286.0, ['⎫', '⎬', '⎭']);
    s.text(265.0, 272.8, 12.0, "= A");
    let lines = s.lines();
    assert!(lines.iter().any(|l| l.contains(r"\begin{matrix}") && l.contains(r"\right\}")), "{lines:?}");
    // Lines of prose beside a brace are not joined.
    let mut s = Sheet::new();
    s.text(100.0, 263.9, 12.0, "Answer one question");
    s.text(100.0, 281.9, 12.0, "from this section");
    tall_brace(&mut s, 215.0, 254.0, 286.0, ['⎫', '⎬', '⎭']);
    assert!(!s.lines().iter().any(|l| l.contains("matrix")), "{:?}", s.lines());
}

#[test]
fn conditions_centred_in_their_column_are_still_a_column() {
    let mut s = Sheet::new();
    s.text(100.0, 290.0, 12.0, "F =");
    tall_brace(&mut s, 125.0, 255.0, 325.0, ['⎧', '⎨', '⎩']);
    for (k, (value, at, condition)) in [("0", 190.0, "x < 2"), ("x + 3", 181.0, "2 < x < 5"), ("1", 190.0, "x > 5")].into_iter().enumerate() {
        let base = 270.0 + 22.0 * k as f32;
        s.text(135.0, base, 12.0, value);
        s.text(at, base, 12.0, condition);
    }
    let line = s.lines().join("\n");
    assert_eq!(line.matches(" & ").count(), 3, "{line}");
}

#[test]
fn a_mass_number_belongs_to_the_element_after_it() {
    let mut s = Sheet::new();
    let end = s.text(100.0, 300.0, 11.0, "peaks in the ");
    let next = s.glyph('1', end, 296.2, 8.2);
    // (A 1 has wide room on both sides.)
    let g = s.last();
    (g.x0, g.x1) = (g.lx0 + 0.9, g.lx1 - 1.5);
    let end = s.glyph('H', next, 300.0, 11.0);
    s.text(end + 3.0, 300.0, 11.0, "spectrum");
    let line = s.lines().join(" ");
    assert!(line.contains(r"in the ${}^{1}\mathrm{H}$ spectrum"), "{line}");
}

#[test]
fn a_bare_root_before_a_tall_bracket_covers_it() {
    let mut s = Sheet::new();
    s.text(100.0, 300.0, 12.0, "v = ");
    let tall = |s: &mut Sheet, ch: char, x: f32| {
        s.glyph(ch, x, 300.0, 12.0);
        let g = s.last();
        (g.y0, g.y1, g.size, g.font) = (282.0, 312.0, 26.0, "SymbolMT".into());
        (g.x1, g.lx1) = (x + 8.0, x + 8.0);
    };
    tall(&mut s, '√', 130.0);
    tall(&mut s, '(', 139.0);
    s.text(149.0, 293.0, 12.0, "ag");
    s.stroke(&[[148.0, 297.0], [164.0, 297.0]]);
    s.text(153.0, 308.0, 12.0, "2");
    tall(&mut s, ')', 166.0);
    let line = s.lines().join(" ");
    assert!(line.contains(r"\sqrt{(\frac{\text{ag}}{2})}"), "{line}");
}

// ── Drawings and their labels ───────────────────────────────────────────────

#[test]
fn a_molecule_drawn_atom_by_atom_is_a_picture() {
    let mut s = Sheet::new();
    // H–C–C–H with hydrogens over and under each carbon.
    for x in [200.0, 230.0] {
        s.text(x, 300.0, 11.0, "C");
        s.text(x, 270.0, 11.0, "H");
        s.text(x, 330.0, 11.0, "H");
        s.stroke(&[[x + 3.6, 272.0], [x + 3.6, 290.0]]);
        s.stroke(&[[x + 3.6, 302.0], [x + 3.6, 320.0]]);
    }
    s.stroke(&[[208.5, 296.0], [229.0, 296.0]]);
    let found = drawn_structures(&s.pg);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0][1] <= 263.0 && found[0][3] >= 329.0, "{found:?}");
    // An equals sign between two letters is no molecule.
    let mut s = Sheet::new();
    let end = s.text(200.0, 300.0, 11.0, "C");
    s.stroke(&[[end + 3.0, 295.0], [end + 10.0, 295.0]]);
    s.stroke(&[[end + 3.0, 298.0], [end + 10.0, 298.0]]);
    s.text(end + 13.0, 300.0, 11.0, "O");
    assert!(drawn_structures(&s.pg).is_empty());
}

/// Two drawings side by side, a triangle in each.
fn two_drawings(s: &mut Sheet) {
    for x in [150.0, 330.0] {
        s.frame(x, 200.0, x + 90.0, 280.0);
        s.stroke(&[[x + 10.0, 270.0], [x + 45.0, 210.0], [x + 80.0, 270.0], [x + 10.0, 270.0]]);
        s.stroke(&[[x + 20.0, 265.0], [x + 45.0, 230.0], [x + 70.0, 265.0]]);
    }
}

#[test]
fn a_row_of_names_under_drawings_goes_with_them() {
    let mut s = Sheet::new();
    two_drawings(&mut s);
    s.text(178.0, 294.0, 11.0, "ethene");
    s.text(358.0, 294.0, 11.0, "ethane");
    let lp = layout_page(&s.pg);
    assert_eq!(lp.figures.len(), 2, "{:?}", lp.figures);
    assert!(!lp.lines.iter().any(|l| l.text.contains("ethene")), "{:?}", s.lines());
    assert!(lp.figures.iter().all(|r| r[3] >= 293.0), "{:?}", lp.figures);
}

#[test]
fn a_sentence_under_drawings_stays_text() {
    let mut s = Sheet::new();
    two_drawings(&mut s);
    s.text(75.0, 300.0, 11.0, "Describe one difference between the two shapes shown in the diagram.");
    assert!(s.lines().iter().any(|l| l.starts_with("Describe one difference")), "{:?}", s.lines());
}

/// A chart of two axes and five bars, its foot at `y`.
fn bar_chart(s: &mut Sheet, x: f32, y: f32) {
    s.stroke(&[[x, y - 90.0], [x, y]]);
    s.stroke(&[[x, y], [x + 130.0, y]]);
    for i in 0..5 {
        let left = x + 10.0 + 24.0 * i as f32;
        s.frame(left, y - 25.0 - 12.0 * i as f32, left + 14.0, y);
        s.stroke(&[[left, y - 5.0], [left + 14.0, y - 20.0]]);
    }
}

#[test]
fn the_key_over_each_of_two_charts_goes_with_them() {
    let mut s = Sheet::new();
    s.text(75.0, 170.0, 11.0, "The charts show what each household gained.");
    for x in [90.0, 330.0] {
        for (i, name) in ["Pensions", "House prices", "Total"].iter().enumerate() {
            let base = 200.0 + 13.0 * i as f32;
            s.frame(x, base - 6.5, x + 9.0, base);
            s.text(x + 15.0, base, 11.0, name);
        }
        bar_chart(&mut s, x - 10.0, 340.0);
    }
    let lines = s.lines();
    let lp = layout_page(&s.pg);
    assert!(lines.iter().any(|l| l.starts_with("The charts show")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("Pensions") || l.contains("Total")), "{lines:?} {:?} {:?}", lp.figures, lp.parts);
    assert!(lp.figures.iter().any(|r| r[1] <= 194.0 && r[3] >= 339.0), "{:?}", lp.figures);
}

#[test]
fn boxes_to_tick_before_statements_are_no_key() {
    let mut s = Sheet::new();
    s.text(75.0, 170.0, 11.0, "Which two of these did the household gain from?");
    for (i, name) in ["Pensions", "House prices", "Total"].iter().enumerate() {
        let base = 200.0 + 13.0 * i as f32;
        s.frame(90.0, base - 6.5, 99.0, base);
        s.text(105.0, base, 11.0, name);
    }
    let lines = s.lines();
    assert!(["Pensions", "House prices", "Total"].iter().all(|n| lines.iter().any(|l| l.contains(n))), "{lines:?}");
}

#[test]
fn drawings_lettered_down_the_side_are_one_set() {
    let mut s = Sheet::new();
    s.text(75.0, 170.0, 11.0, "Which diagram shows this?");
    for (i, letter) in ["A", "B", "C"].iter().enumerate() {
        let y = 200.0 + 42.0 * i as f32;
        s.text(80.0, y + 18.0, 11.0, letter);
        s.stroke(&[[120.0, y + 40.0], [150.0, y], [180.0, y + 40.0], [120.0, y + 40.0]]);
        s.stroke(&[[130.0, y + 36.0], [150.0, y + 8.0], [170.0, y + 36.0]]);
    }
    // The last is small: an arrow.
    s.text(80.0, 340.0, 11.0, "D");
    s.stroke(&[[120.0, 336.0], [170.0, 336.0]]);
    s.stroke(&[[164.0, 332.0], [170.0, 336.0], [164.0, 340.0]]);
    let lines = s.lines();
    let lp = layout_page(&s.pg);
    assert!(!lines.iter().any(|l| l == "D"), "{lines:?} {:?} {:?}", lp.figures, lp.parts);
}

#[test]
fn shapes_drawn_on_squared_paper_are_a_picture() {
    let mut s = Sheet::new();
    s.text(75.0, 170.0, 11.0, "Here are three shapes.");
    for i in 0..=16 {
        let x = 100.0 + 15.0 * i as f32;
        s.stroke(&[[x, 200.0], [x, 350.0]]);
    }
    for i in 0..=10 {
        let y = 200.0 + 15.0 * i as f32;
        s.stroke(&[[100.0, y], [340.0, y]]);
    }
    for (i, letter) in ["A", "B", "C"].iter().enumerate() {
        let x = 115.0 + 75.0 * i as f32;
        s.stroke(&[[x, 290.0], [x + 30.0, 230.0], [x + 45.0, 290.0], [x, 290.0]]);
        s.text(x + 22.0, 280.0, 11.0, letter);
    }
    let lp = layout_page(&s.pg);
    assert!(lp.figures.iter().any(|r| r[0] <= 101.0 && r[2] >= 339.0 && r[1] <= 201.0 && r[3] >= 349.0), "{:?}", lp.figures);
}

#[test]
fn a_low_line_raised_between_years_is_a_dash() {
    let mut s = Sheet::new();
    let end = s.text(75.0, 100.0, 11.0, "from 2012");
    s.glyph('_', end, 94.5, 11.0);
    let g = s.last();
    (g.x0, g.x1, g.lx1, g.y0, g.y1) = (end, end + 6.1, end + 6.1, 95.7, 96.4);
    s.text(end + 6.1, 100.0, 11.0, "14 in real terms");
    let mut glyphs = s.pg.glyphs.clone();
    level_low_lines(&mut glyphs);
    assert!(glyphs.iter().any(|g| g.ch == '–' && g.oy == 100.0) && !glyphs.iter().any(|g| g.ch == '_'));
    // A line to write on stays where it is, under the words.
    let mut s = Sheet::new();
    let end = s.text(75.0, 100.0, 11.0, "from 2012");
    s.glyph('_', end, 100.0, 11.0);
    let g = s.last();
    (g.y0, g.y1) = (101.2, 101.9);
    s.text(end + 6.0, 100.0, 11.0, "14");
    let mut glyphs = s.pg.glyphs.clone();
    level_low_lines(&mut glyphs);
    assert!(glyphs.iter().any(|g| g.ch == '_'));
}

// ── What stands in a margin ─────────────────────────────────────────────────

#[test]
fn the_line_numbers_of_a_source_are_told_from_its_text() {
    let mut s = Sheet::new();
    for i in 0..12 {
        let base = 100.0 + 14.0 * i as f32;
        s.text(90.0, base, 11.0, "The council had promised that the work would be finished before");
        if (i + 1) % 5 == 0 {
            s.text(60.0, base, 11.0, &(i + 1).to_string());
        }
    }
    let lp = layout_page(&s.pg);
    let numbers: Vec<u32> = lp.line_numbers.values().copied().collect();
    assert_eq!(numbers, [5, 10]);
    assert!(lp.lines.iter().all(|l| l.text.trim_start().starts_with("The council")), "{:?}", s.lines());
}

#[test]
fn numbers_beside_some_lines_only_count_nothing() {
    let mut s = Sheet::new();
    for i in 0..6 {
        let base = 100.0 + 14.0 * i as f32;
        s.text(90.0, base, 11.0, "The council had promised that the work would be finished before");
        if i == 1 || i == 3 {
            s.text(60.0, base, 11.0, &(i + 1).to_string());
        }
    }
    assert!(layout_page(&s.pg).line_numbers.is_empty());
}

#[test]
fn numbers_down_the_margin_of_an_article_name_its_paragraphs() {
    let mut s = Sheet::new();
    s.faced(470.0, 90.0, 11.0, "Arial-BoldMT", false, true, "Paragraph");
    for (n, from) in [(1, 110.0), (2, 166.0), (3, 222.0)] {
        for (k, l) in ["Engines burn their fuel at a high temperature, and the gas that", "leaves them is still hot enough to turn a second engine, which is", "how the station gets more from each tonne of gas."].iter().enumerate() {
            s.text(60.0, from + 14.0 * k as f32, 11.0, l);
        }
        s.text(516.0, from + 14.0, 11.0, &n.to_string());
    }
    let mut lines = layout_page(&s.pg).lines;
    name_paragraphs(&s.pg, &mut lines);
    let text: Vec<&str> = lines.iter().map(|l| l.text.trim()).collect();
    for n in 1..=3 {
        let at = text.iter().position(|t| *t == format!("Paragraph {n}")).unwrap_or_else(|| panic!("{n}: {text:?}"));
        assert!(text[at + 1].starts_with("Engines burn"), "{text:?}");
    }
}

// ── Words ───────────────────────────────────────────────────────────────────

#[test]
fn a_gap_typed_in_dots_and_ellipses_is_one_gap() {
    assert_eq!(even_dots("$= ........\\ldots$").map(|t| t.contains("ldots")), Some(false));
    assert!(even_dots("and so on ...").is_none());
}

#[test]
fn a_root_with_nothing_under_it_is_a_tick() {
    assert_eq!(printed_ticks("Tick ($\\sqrt{}$) one box"), "Tick (√) one box");
    assert_eq!(printed_ticks("$\\sqrt{3}$"), "$\\sqrt{3}$");
}

#[test]
fn a_question_that_names_its_drawing_is_told_from_one_that_asks_for_it() {
    assert!(names_drawing("The diagram shows a source of sound and an observer."));
    assert!(!names_drawing("Draw a labelled diagram of the apparatus."));
    assert!(asks_for_drawing("Draw a labelled diagram of the apparatus."));
}

#[test]
fn turned_signs_and_scales_are_read() {
    assert_eq!((quarter_turns(0.0), quarter_turns(45.0)), (None, None));
    assert!(quarter_turns(90.0).is_some() && quarter_turns(270.0).is_some() && quarter_turns(90.0) != quarter_turns(270.0));
    assert_eq!((scale_value("0.25"), scale_value("1 000"), scale_value("Jan")), (Some(0.25), Some(1000.0), None));
    assert!(is_element("Cl") && is_element("H") && !is_element("Qz"));
}

#[test]
fn an_italic_face_known_on_one_page_is_known_on_all() {
    let page = |face: &str, known: bool| {
        let mut s = Sheet::new();
        s.faced(100.0, 300.0, 11.0, face, known, false, "x");
        if known {
            s.pg.italic_faces.push(face.to_string());
        }
        s.pg
    };
    let mut pages = vec![page("CIDFont+F2", false), page("CIDFont+F2", true), page("CIDFont+F3", false)];
    share_italics(&mut pages);
    assert_eq!(pages.iter().map(|p| p.glyphs[0].italic).collect::<Vec<_>>(), [true, true, false]);
}

// ── What is printed between two questions ───────────────────────────────────

/// Two questions down one page, with `between` printed after the first.
fn two_questions(first: &[&str], between: &[&str], second: &str) -> Sheet {
    let mut s = Sheet::new();
    let mut y = 80.0;
    s.faced(50.0, y, 11.0, "Arial-BoldMT", false, true, "1");
    for l in first {
        s.text(75.0, y, 11.0, l);
        y += 14.0;
    }
    y += 6.0;
    s.faced(520.0, y, 11.0, "Arial-BoldMT", false, true, "[2]");
    y += 30.0;
    for l in between {
        s.text(75.0, y, 11.0, l);
        y += 14.0;
    }
    y += 16.0;
    s.faced(50.0, y, 11.0, "Arial-BoldMT", false, true, "2");
    s.text(75.0, y, 11.0, second);
    s.faced(520.0, y + 20.0, 11.0, "Arial-BoldMT", false, true, "[3]");
    s
}

#[test]
fn a_scenario_with_a_lettered_list_goes_to_the_question_it_is_for() {
    let s = two_questions(
        &["What is a contract?"],
        &["Read the information below and answer question 2.", "Asha agreed these terms with Ben:", "(a) the buyer must pay within 30 days;", "(b) the seller must deliver the goods."],
        "Advise Asha whether the terms bind her.",
    );
    let q2 = s.question(2);
    assert!(q2.contains("(a) the buyer must pay") && q2.contains("Asha agreed"), "{q2}");
    assert!(!s.question(1).contains("Asha"), "{}", s.question(1));
}

#[test]
fn lines_of_a_question_that_was_missed_stay_on_a_card() {
    let s = two_questions(&["What is a contract?"], &["The buyer paid late.", "(a) State one remedy the seller has. (4)"], "Advise Asha whether the terms bind her.");
    assert!(s.question(1).contains("State one remedy"), "{} // {}", s.question(1), s.question(2));
    // (Under a heading of its own, too; and the card is flagged.)
    let s = two_questions(&["What is a contract?"], &["SECTION B", "The buyer paid late.", "(a) State one remedy the seller has. (4)"], "Advise Asha whether the terms bind her.");
    assert!(s.question(1).contains("State one remedy"), "{} // {}", s.question(1), s.question(2));
    let pages = layout_document(vec![s.pg.clone()]);
    let flagged: Vec<bool> = build_layout_map(&pages).questions.iter().map(|q| question_body(&pages, q).holds_missed).collect();
    assert_eq!(flagged, [true, false]);
}

/// Edexcel IGCSE English Literature 2022 P2 Q2: a set text whose title opens
/// with an article is a heading, not option A.
#[test]
fn a_title_that_starts_with_a_is_a_heading() {
    let page = |rows: &[(&str, bool)]| {
        let mut s = asked(&["Discuss the setting of the novel."]);
        s.faced(520.0, 130.0, 11.0, "Arial-BoldMT", false, true, "[30]");
        for (i, (t, bold)) in rows.iter().enumerate() {
            s.faced(50.0, 170.0 + 20.0 * i as f32, 11.0, "Arial-BoldMT", false, *bold, t);
        }
        s.faced(50.0, 290.0, 11.0, "Arial-BoldMT", false, true, "2");
        s.text(75.0, 290.0, 11.0, "Discuss one character of the play.");
        s.faced(520.0, 310.0, 11.0, "Arial-BoldMT", false, true, "[30]");
        s.question(2)
    };
    let q2 = page(&[("A View from the Bridge, Arthur Miller", true)]);
    assert!(q2.contains("A View from the Bridge"), "{q2}");
    let q2 = page(&[("A The village", true), ("B The town", true), ("C The farm", true)]);
    assert!(!q2.contains("The village"), "{q2}");
}

#[test]
fn a_source_that_speaks_like_an_instruction_is_kept_whole() {
    let s = two_questions(
        &["What is a contract?"],
        &[
            "Use this information to answer question 2.",
            "There are 25 students in a class. 14 study French.",
            "Their teacher tells them that anyone can join the club but",
            "if you miss three meetings in a row then your place goes to",
            "the next person. You can join again in the new year.",
        ],
        "How many students do not study French?",
    );
    let q2 = s.question(2);
    for kept in ["There are 25 students", "if you miss three meetings", "the next person"] {
        assert!(q2.contains(kept), "{kept}: {q2}");
    }
}

#[test]
fn an_instruction_about_the_paper_stays_off_the_card() {
    let s = two_questions(&["What is a contract?"], &["SECTION B", "Answer all questions in this section.", "You should spend about 20 minutes on this section."], "Advise Asha whether the terms bind her.");
    for n in [1, 2] {
        assert!(!s.question(n).contains("this section"), "{}", s.question(n));
    }
}

#[test]
fn a_table_printed_over_the_page_stays_with_the_question_that_names_it() {
    let mut a = Sheet::new();
    a.faced(50.0, 700.0, 11.0, "Arial-BoldMT", false, true, "1");
    a.text(75.0, 700.0, 11.0, "Complete Table 2 with the missing values.");
    a.faced(520.0, 720.0, 11.0, "Arial-BoldMT", false, true, "[2]");
    let mut b = Sheet::new();
    b.pg.page = 1;
    b.faced(250.0, 80.0, 11.0, "Arial-BoldMT", false, true, "Table 2");
    b.text(75.0, 100.0, 11.0, "The rate was 12 at noon and rose to 15 by the evening.");
    b.faced(50.0, 160.0, 11.0, "Arial-BoldMT", false, true, "2");
    b.text(75.0, 160.0, 11.0, "Explain why the rate of a reaction rises.");
    b.faced(520.0, 180.0, 11.0, "Arial-BoldMT", false, true, "[3]");
    let pages = layout_document(vec![a.pg, b.pg]);
    let map = build_layout_map(&pages);
    let body = |n: u32| map.questions.iter().find(|q| q.number == n).map(|q| question_body(&pages, q).text).unwrap_or_default();
    assert!(body(1).contains("The rate was 12 at noon"), "{} // {}", body(1), body(2));
    assert!(!body(2).contains("The rate was 12"), "{}", body(2));
}

#[test]
fn a_web_address_goes_on_over_a_line_but_not_into_the_next_sentence() {
    assert!(crate::flow::runs_tight("See https://www.who.int/", "news/item"));
    assert!(crate::flow::runs_tight("See www.example.", "com/news for more"));
    assert!(!crate::flow::runs_tight("It is published at www.who.int.", "Researchers say so."));
}

#[test]
fn a_caption_under_drawings_goes_with_them_when_a_line_above_it_is_parted() {
    // "3" of a graph's scale shares its line with the text beside the graph.
    let mut s = Sheet::new();
    s.stroke(&[[80.0, 100.0], [80.0, 220.0]]);
    s.stroke(&[[80.0, 220.0], [230.0, 220.0]]);
    s.stroke(&[[80.0, 215.0], [120.0, 150.0], [170.0, 170.0], [225.0, 110.0]]);
    for (i, t) in ["The gas was kept at a very", "high pressure in the tank", "until the valve was opened", "by the engineer on duty."].iter().enumerate() {
        s.text(300.0, 120.0 + 14.0 * i as f32, 11.0, t);
    }
    s.text(68.0, 134.0, 11.0, "3");
    s.text(75.0, 262.0, 11.0, "These two shapes are used in the valve:");
    for x in [150.0, 330.0] {
        s.frame(x, 280.0, x + 90.0, 360.0);
        s.stroke(&[[x + 10.0, 350.0], [x + 45.0, 290.0], [x + 80.0, 350.0], [x + 10.0, 350.0]]);
    }
    s.text(178.0, 374.0, 11.0, "ethene");
    s.text(358.0, 374.0, 11.0, "ethane");
    let lines = s.lines();
    assert!(lines.iter().any(|l| l.starts_with("These two shapes")), "{lines:?}");
    assert!(lines.iter().any(|l| l == "high pressure in the tank"), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("ethene")), "{lines:?}");
}

// ── Small drawings, and drawings made of boxes and arrows ───────────────────

impl Sheet {
    /// A level or upright arrow from `a` to `z`, its head drawn at the end.
    fn arrow(&mut self, a: [f32; 2], z: [f32; 2]) {
        self.stroke(&[a, z]);
        let (dx, dy) = ((z[0] - a[0]).signum() * f32::from(z[0] != a[0]), (z[1] - a[1]).signum() * f32::from(z[1] != a[1]));
        self.stroke(&[[z[0] - 2.4 * dy, z[1] - 2.4 * dx], [z[0] + 6.0 * dx, z[1] + 6.0 * dy], [z[0] + 2.4 * dy, z[1] + 2.4 * dx], [z[0] - 2.4 * dy, z[1] - 2.4 * dx]]);
        let head = self.pg.paths.last_mut().unwrap();
        (head.filled, head.stroked) = (true, false);
    }

    /// What the page shows as pictures.
    fn drawn(&self) -> Vec<[f32; 4]> {
        let lp = layout_page(&self.pg);
        lp.figures.iter().chain(&lp.strays).copied().collect()
    }
}

fn holds(rects: &[[f32; 4]], b: [f32; 4]) -> bool {
    rects.iter().any(|r| r[0] <= b[0] + 1.0 && r[1] <= b[1] + 1.0 && r[2] >= b[2] - 1.0 && r[3] >= b[3] - 1.0)
}

/// OCR A Chemistry Jun 2017 Q16: compound B, a zigzag 16 pt tall.
#[test]
fn a_carbon_chain_as_low_as_a_line_of_text_is_a_drawing() {
    let mut s = asked(&["The structure of compound B is shown."]);
    s.stroke(&[[200.0, 160.0], [218.0, 146.0], [236.0, 160.0], [254.0, 146.0], [272.0, 160.0]]);
    assert!(holds(&s.drawn(), [200.0, 146.0, 272.0, 160.0]), "{:?}", s.drawn());
    // An arrow on its own is a sign.
    let mut s = asked(&["The gas passes from one flask to the next."]);
    s.arrow([200.0, 150.0], [270.0, 150.0]);
    assert!(s.drawn().is_empty(), "{:?}", s.drawn());
}

/// AQA Chemistry Jun 2019 Q5: the bonds at the head of a table of energies.
#[test]
fn a_table_with_pictures_for_headings_is_a_picture() {
    let table = |pictures: bool| {
        let mut s = asked(&["The table shows some bond energies."]);
        for y in [140.0, 166.0, 192.0] {
            s.stroke(&[[80.0, y], [400.0, y]]);
        }
        for x in [80.0, 160.0, 240.0, 320.0, 400.0] {
            s.stroke(&[[x, 140.0], [x, 192.0]]);
        }
        s.text(86.0, 157.0, 11.0, "Bond");
        s.text(86.0, 183.0, 11.0, "Energy");
        for (i, v) in ["391", "498", "945"].iter().enumerate() {
            let x = 160.0 + 80.0 * i as f32;
            s.text(x + 30.0, 183.0, 11.0, v);
            if pictures {
                s.pg.images.push([x + 20.0, 146.0, x + 60.0, 160.0]);
            } else {
                s.text(x + 30.0, 157.0, 11.0, "NH");
            }
        }
        s
    };
    let s = table(true);
    assert!(holds(&s.drawn(), [80.0, 140.0, 400.0, 192.0]), "{:?}", s.drawn());
    assert!(!s.lines().iter().any(|l| l.contains("391")), "{:?}", s.lines());
    let s = table(false);
    assert!(s.drawn().is_empty(), "{:?}", s.drawn());
    assert!(s.lines().iter().any(|l| l.contains("| Energy | 391 | 498 | 945 |")), "{:?}", s.lines());
}

/// AQA Geography Jun 2019 P3 Q4: "1 → 10" in a frame with its key.
#[test]
fn a_scale_in_its_frame_is_a_drawing() {
    let mut s = asked(&["Study the results of the survey."]);
    s.frame(200.0, 140.0, 330.0, 218.0);
    s.text(208.0, 156.0, 11.0, "Scale");
    s.text(208.0, 176.0, 11.0, "1");
    s.arrow([218.0, 172.0], [290.0, 172.0]);
    s.text(302.0, 176.0, 11.0, "10");
    s.text(208.0, 196.0, 11.0, "Very");
    s.text(302.0, 196.0, 11.0, "Very");
    s.text(208.0, 209.0, 11.0, "poor");
    s.text(300.0, 209.0, 11.0, "good");
    assert!(holds(&s.drawn(), [200.0, 140.0, 330.0, 218.0]), "{:?}", s.drawn());
    assert!(!s.lines().iter().any(|l| l.contains("Very")), "{:?}", s.lines());
}

/// CIE Computer Science Nov 2020 P4 Q6: a linked list; OCR B Biology Jun
/// 2023 P4 Q7: a Punnett square.
#[test]
fn boxes_that_arrows_lead_to_are_a_drawing() {
    let mut s = asked(&["The diagram represents a linked list."]);
    for (i, t) in ["A", "B", "C"].iter().enumerate() {
        let x = 100.0 + 110.0 * i as f32;
        s.frame(x, 130.0, x + 50.0, 160.0);
        s.frame(x + 50.0, 130.0, x + 80.0, 160.0);
        s.text(x + 20.0, 149.0, 11.0, t);
        if i < 2 {
            s.arrow([x + 65.0, 145.0], [x + 102.0, 145.0]);
        }
    }
    assert!(holds(&s.drawn(), [100.0, 130.0, 400.0, 160.0]), "{:?}", s.drawn());

    let mut s = asked(&["Complete the Punnett square."]);
    for (x, y) in [(264.0, 140.0), (316.0, 140.0), (264.0, 201.0), (316.0, 201.0), (264.0, 253.0), (316.0, 253.0), (203.0, 201.0), (203.0, 253.0)] {
        s.frame(x, y, x + 52.0, y + 52.0);
        s.text(x + 6.0, y + 40.0, 11.0, "..........");
    }
    s.text(160.0, 164.0, 11.0, "Father’s gametes");
    s.arrow([246.0, 160.0], [253.0, 160.0]);
    s.arrow([229.0, 184.0], [229.0, 191.0]);
    assert!(holds(&s.drawn(), [203.0, 140.0, 368.0, 305.0]), "{:?}", s.drawn());
}

/// Eduqas Biology Jun 2023 C1 Q3: the stages of glycolysis.
#[test]
fn words_joined_by_arrows_down_a_column_are_a_drawing() {
    let mut s = asked(&["The diagram shows some stages of respiration."]);
    for (i, t) in ["Glucose", "Triose phosphate", "Pyruvate"].iter().enumerate() {
        let y = 140.0 + 44.0 * i as f32;
        s.text(190.0, y, 11.0, t);
        if i < 2 {
            s.arrow([206.0, y + 4.0], [206.0, y + 25.0]);
        }
    }
    let drawn = s.drawn();
    assert!(holds(&drawn, [200.0, 144.0, 212.0, 209.0]), "{drawn:?}");
    assert!(!s.lines().iter().any(|l| l.contains("Triose")), "{:?}", s.lines());
}

/// A program's own gap stays in it (CIE Computer Science Nov 2020 P4 Q6).
#[test]
fn a_line_of_a_program_that_ends_in_a_gap_is_kept() {
    let mut s = asked(&["Complete the algorithm."]);
    for (i, t) in ["IF Found = TRUE", "RETURN ..............................", "ELSE", "RETURN -1", "ENDIF"].iter().enumerate() {
        let from = s.pg.glyphs.len();
        s.faced(90.0, 130.0 + 16.0 * i as f32, 10.0, "CourierNewPSMT", false, false, t);
        // (Every letter of the face is as wide.)
        let mut x = 90.0;
        for (k, ch) in t.chars().enumerate() {
            if ch != ' ' {
                let n = from + t.chars().take(k).filter(|c| *c != ' ').count();
                let g = &mut s.pg.glyphs[n];
                (g.mono, g.ox, g.x0, g.x1, g.lx0, g.lx1) = (true, x, x + 0.5, x + 5.5, x, x + 6.0);
            }
            x += 6.0;
        }
        s.pg.spaces.retain(|p| (p[0] - 130.0 - 16.0 * i as f32).abs() > 0.1);
        for (k, _) in t.chars().enumerate().filter(|(_, c)| *c == ' ') {
            s.pg.spaces.push([130.0 + 16.0 * i as f32, 90.0 + 6.0 * k as f32, 96.0 + 6.0 * k as f32]);
        }
    }
    assert!(s.lines().iter().any(|l| l.starts_with("RETURN ....")), "{:?}", s.lines());
}

#[test]
fn boxes_to_fill_are_shown_where_the_question_asks_for_them() {
    for t in ["Complete the binary register for the denary number", "Show the state of the linked list after the node is added.", "Write the letters in the boxes to give the correct order"] {
        assert!(asks_to_fill_boxes(t), "{t}");
    }
    for t in ["Explain what a register is.", "State the purpose of a stack.", "Tick one box."] {
        assert!(!asks_to_fill_boxes(t), "{t}");
    }
}

/// Eduqas Biology Jun 2023 C1 Q3: "(dm³)" over a bar that ends before its
/// bracket, and a left side on two lines.
#[test]
fn a_word_equation_keeps_its_brackets_and_its_left_side() {
    let mut s = asked(&["Use the formula to find the concentration."]);
    s.text(75.0, 154.4, 11.0, "blood glucose");
    s.text(75.0, 166.4, 11.0, "concentration");
    s.text(206.5, 160.4, 11.0, "=");
    s.text(246.0, 153.4, 11.0, "mass of glucose");
    let end = s.text(246.0 + 78.0, 153.4, 11.0, " (mg");
    s.glyph(')', end, 153.4, 11.0);
    s.stroke(&[[246.0, 157.5], [end - 0.5, 157.5]]);
    s.text(280.0, 167.4, 11.0, "18");
    let lines = s.lines();
    assert!(lines.iter().any(|l| l.starts_with("blood glucose concentration $=") && l.contains("(mg)}}{18}")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.trim() == "concentration" || l.ends_with("glucose )")), "{lines:?}");
}

/// WJEC Further Maths Jun 2024 Q4: "-0·24y" with room after its point.
#[test]
fn a_decimal_with_room_after_its_point_is_one_number() {
    let mut s = Sheet::new();
    let end = s.text(100.0, 300.0, 12.0, "The gradient is 0");
    let point = s.glyph('⋅', end, 300.0, 12.0);
    s.text(point + 1.6, 300.0, 12.0, "24 exactly.");
    read_middle_dot_decimals(&mut s.pg.glyphs);
    assert!(s.lines()[0].contains("0.24"), "{:?}", s.lines());
}

/// AQA Computer Science Jun 2019 and OCR Design & Technology 2023: a paper's
/// directions between a source's lines.
#[test]
fn directions_about_the_answer_document_stay_off_the_card() {
    let s = two_questions(
        &["What is a contract?"],
        &[
            "SECTION B",
            "Enter your answers to Section B in your Electronic Answer Document.",
            "You must save this document at regular intervals.",
            "The question in this section asks you to write program code.",
            "You are advised to save your program at regular intervals.",
        ],
        "Write a program that reverses a string.",
    );
    let q2 = s.question(2);
    assert!(q2.contains("write program code"), "{q2}");
    assert!(!q2.contains("save") && !q2.contains("Electronic"), "{q2}");
    let s = two_questions(&["What is a contract?"], &["You need to answer question 2 about one of these products.", "You must tick one box below to indicate your chosen product.", "Product 1: Cube seat"], "Describe how it is made.");
    assert!(!s.question(2).contains("tick one box"), "{}", s.question(2));
}

/// Terms in two columns of boxes to join with lines; the same terms in a
/// table are text.
#[test]
fn a_task_to_draw_lines_between_boxes_is_one_picture() {
    let boxes = |task: &str| {
        let mut s = asked(&[task]);
        s.text(110.0, 128.0, 11.0, "Hormone");
        s.text(330.0, 128.0, 11.0, "Effect");
        for (i, (a, b)) in [("Insulin", "Lowers glucose"), ("Adrenaline", "Raises the pulse"), ("Glucagon", "Raises glucose")].iter().enumerate() {
            let y = 140.0 + 40.0 * i as f32;
            s.frame(100.0, y, 190.0, y + 24.0);
            s.frame(310.0, y, 430.0, y + 24.0);
            s.text(108.0, y + 16.0, 11.0, a);
            s.text(318.0, y + 16.0, 11.0, b);
        }
        s
    };
    let task = |s: &Sheet| matching_tasks(&s.pg, &layout_page(&s.pg).lines);
    let s = boxes("Draw one line from each hormone to its effect.");
    // The headings go with the boxes.
    assert!(holds(&s.drawn(), [100.0, 121.0, 430.0, 244.0]), "{:?}", s.drawn());
    assert!(!s.lines().iter().any(|l| l.contains("Insulin") || l.contains("Hormone")), "{:?}", s.lines());
    assert!(task(&boxes("Name the gland that makes each hormone.")).is_empty());
}

/// A grid of ruled cells with its rows of text, for tables.
fn grid(s: &mut Sheet, xs: &[f32], y: f32, rows: &[&[&str]]) -> f32 {
    let end = y + 20.0 * rows.len() as f32;
    for k in 0..=rows.len() {
        let at = y + 20.0 * k as f32;
        s.stroke(&[[xs[0], at], [xs[xs.len() - 1], at]]);
    }
    for &x in xs {
        s.stroke(&[[x, y], [x, end]]);
    }
    for (r, row) in rows.iter().enumerate() {
        for (c, t) in row.iter().enumerate() {
            s.text(xs[c] + 6.0, y + 20.0 * r as f32 + 14.0, 11.0, t);
        }
    }
    end
}

#[test]
fn two_tables_close_together_stay_two() {
    let mut s = asked(&["The tables show two sets of data."]);
    let end = grid(&mut s, &[80.0, 200.0, 320.0], 120.0, &[&["Name", "Age"], &["Asha", "14"], &["Ben", "15"]]);
    grid(&mut s, &[80.0, 160.0, 240.0, 320.0], end + 6.0, &[&["Item", "Price", "Stock"], &["Pen", "20", "7"], &["Ink", "90", "3"]]);
    let text = s.lines().join("\n");
    for row in ["| Name | Age |", "| Ben | 15 |", "| Item | Price | Stock |", "| Ink | 90 | 3 |"] {
        assert!(text.contains(row), "{row}: {text}");
    }
    assert_eq!(text.matches("\n| --- |").count(), 2, "{text}");
}

#[test]
fn a_first_row_that_names_its_columns_is_the_header() {
    let table = |rows: &[&[&str]]| {
        let mut s = asked(&["The table shows some data."]);
        grid(&mut s, &[80.0, 200.0, 320.0], 120.0, rows);
        s.lines().join("\n")
    };
    let text = table(&[&["Drink", "Number sold"], &["Tea", "120"], &["Juice", "95"]]);
    assert!(text.contains("| Drink | Number sold |\n| --- |"), "{text}");
    // A row of labels over more labels is none.
    let text = table(&[&["Adults", "arrive early"], &["Children", "arrive late"], &["Staff", "stay all day"]]);
    assert!(!text.contains("| Adults | arrive early |\n| --- |"), "{text}");
}

/// Edexcel's languages: "Example: … ☒ B kitchen", and an answer written over
/// the dots left for it.
#[test]
fn the_answer_filled_in_for_an_example_is_shown() {
    let mut s = asked(&["Put a cross in the correct box."]);
    s.text(75.0, 130.0, 11.0, "Example: The waiter came out of the");
    for (i, t) in ["A garden", "B kitchen", "C office", "D hall"].iter().enumerate() {
        let y = 146.0 + 18.0 * i as f32;
        s.frame(80.0, y, 90.0, y + 10.0);
        s.text(100.0, y + 9.0, 11.0, t);
        if i == 1 {
            s.stroke(&[[80.0, y], [90.0, y + 10.0]]);
            s.stroke(&[[90.0, y], [80.0, y + 10.0]]);
        }
    }
    let page = layout_page(&s.pg);
    let marked: Vec<&str> = page.lines.iter().map(|l| l.text.as_str()).filter(|t| t.contains('☒')).collect();
    assert!(matches!(marked.as_slice(), [t] if t.contains("kitchen")), "{marked:?}");

    let mut s = asked(&["Complete the sentences."]);
    let end = s.text(75.0, 130.0, 11.0, "Ejemplo: Venden regalos en la ");
    s.text(end, 130.0, 11.0, &".".repeat(30));
    s.text(end + 30.0, 127.0, 11.0, "SOL");
    let text = s.lines().join("\n");
    assert!(text.contains("Venden regalos en la SOL"), "{text}");
}

#[test]
fn a_hyphen_after_a_greek_letter_is_no_minus() {
    let mut s = Sheet::new();
    let end = s.text(100.0, 300.0, 11.0, "The nucleus emits a ");
    s.text(end, 300.0, 11.0, "β−particle and then γ−rays.");
    let line = s.lines().join(" ");
    assert!(line.contains(r"$\beta$-particle") && line.contains(r"$\gamma$-rays"), "{line}");
}

/// OCR A Chemistry: ¹³¹ over ₅₃, before the I they belong to.
#[test]
fn the_two_numbers_of_a_nuclide_go_with_its_symbol() {
    let mut s = Sheet::new();
    let end = s.text(100.0, 300.0, 11.0, "The isotope ");
    let mut x = end;
    for d in "131".chars() {
        x = s.glyph(d, x, 295.8, 7.0);
    }
    let mut y = x - 7.0;
    for d in "53".chars() {
        y = s.glyph(d, y, 302.6, 7.0);
    }
    let end = s.glyph('I', x, 300.0, 11.0);
    s.text(end, 300.0, 11.0, " is used in medicine.");
    let lines = s.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(r"{}^{131}_{53}\mathrm{I}") || lines[0].contains(r"{}_{53}^{131}\mathrm{I}"), "{lines:?}");
}

/// Economics CIE: "Which row of the table …?" with its rows lettered.
#[test]
fn options_set_as_a_table_keep_its_headings() {
    let mut s = asked(&["Which row describes a public good?"]);
    grid(&mut s, &[80.0, 110.0, 220.0, 330.0], 120.0, &[&["", "excludable", "rival"], &["A", "no", "no"], &["B", "no", "yes"], &["C", "yes", "no"], &["D", "yes", "yes"]]);
    let q = s.question(1);
    for row in ["A excludable: no; rival: no", "B excludable: no; rival: yes", "D excludable: yes; rival: yes"] {
        assert!(q.contains(row), "{row}: {q}");
    }
}

/// One total is printed after the writing space for whichever question is
/// answered (Eduqas English Literature); CIE's language papers print one
/// under a group of questions.
#[test]
fn a_total_printed_for_several_questions_is_read_for_each() {
    let page = |marks: [&str; 2], foot: &[&str]| {
        let mut s = Sheet::new();
        for (i, (n, t)) in [("1", "Discuss the first poem."), ("2", "Discuss the second poem.")].iter().enumerate() {
            let y = 80.0 + 60.0 * i as f32;
            s.faced(50.0, y, 11.0, "Arial-BoldMT", false, true, n);
            s.text(75.0, y, 11.0, t);
            if !marks[i].is_empty() {
                s.faced(520.0, y + 16.0, 11.0, "Arial-BoldMT", false, true, marks[i]);
            }
        }
        for (i, t) in foot.iter().enumerate() {
            s.text(75.0 + if t.starts_with('[') { 400.0 } else { 0.0 }, 240.0 + 40.0 * i as f32, 11.0, t);
        }
        s
    };
    let s = page(["", ""], &["Please write your chosen question number here (1, 2)", "[Total: 40]"]);
    let pages = layout_document(vec![s.pg.clone()]);
    let marks: Vec<Option<u32>> = build_layout_map(&pages).questions.iter().map(|q| question_body(&pages, q).footer_marks).collect();
    assert_eq!(marks, [Some(40), Some(40)]);
    // A total the group's own marks add up to is no question's.
    let s = page(["[2]", "[4]"], &["[Total: 6]"]);
    assert!(s.question(2).contains("[4]") && !s.question(2).contains("Total"), "{}", s.question(2));
    let s = page(["[2]", "[4]"], &["[Total: 9]"]);
    let pages = layout_document(vec![s.pg.clone()]);
    let last = question_body(&pages, &build_layout_map(&pages).questions[1]);
    assert!(last.footer_marks == Some(9) || last.text.contains("Total"), "{last:?}");
}

/// Eduqas Computer Science 2024 Q2: "R.S" in code type, a bar over the S.
#[test]
fn a_bar_over_a_boolean_letter_is_kept() {
    let line = |barred: bool| {
        let mut s = Sheet::new();
        let from = s.pg.glyphs.len();
        s.text(100.0, 300.0, 11.0, "R.S");
        for g in &mut s.pg.glyphs[from..] {
            (g.mono, g.font) = (true, "CourierNewPSMT".into());
        }
        if barred {
            let (x0, x1) = (s.last().x0, s.last().x1);
            s.stroke(&[[x0, 290.6], [x1, 290.6]]);
        }
        read_boolean_algebra(&mut s.pg);
        s.lines().join(" ")
    };
    assert_eq!(line(true), r"$R.\bar{S}$");
    assert!(!line(false).contains("bar"), "{}", line(false));
}

#[test]
fn an_image_written_into_the_page_does_not_hide_what_follows() {
    let page = b"BT (BI ID) Tj ET\nq BI /W 8 /H 1 /BPC 1 ID \x00\xff EI\x01\x02\n EI Q\nBT (after) Tj ET";
    assert_eq!(&without_inline_images(page)[..], &b"BT (BI ID) Tj ET\nq  Q\nBT (after) Tj ET"[..], "the image goes, the letters inside its data and inside a string do not count");
    let none = b"BT (a \\) BI ) Tj ET";
    assert!(matches!(without_inline_images(none), std::borrow::Cow::Borrowed(_)), "a page without one is left as it is");
}

// ── Powers, ticks and groups of digits ──────────────────────────────────────

#[test]
fn a_letter_whose_tail_reaches_under_a_power_parts_it_from_the_next() {
    let mut s = asked(&["Circle the highest common factor."]);
    let mut x = s.text(200.0, 140.0, 11.0, "12");
    x = s.faced(x, 140.0, 12.0, "TimesNewRomanPS-ItalicMT", true, false, "x");
    x = s.text(x, 134.5, 8.0, "3");
    let y = s.pg.glyphs.len();
    x = s.faced(x, 140.0, 12.0, "TimesNewRomanPS-ItalicMT", true, false, "y");
    s.pg.glyphs[y].x0 -= 1.2;
    s.text(x, 134.5, 8.0, "2");
    let q = s.question(1);
    assert!(q.contains("12x^{3}y^{2}"), "{q}");
}

#[test]
fn a_root_sign_drawn_as_a_tick_is_one() {
    let mut s = Sheet::new();
    let x = s.text(75.0, 140.0, 11.0, "Tick (");
    let x = s.faced(x, 140.0, 11.0, "Gadget", false, false, "√");
    let x = s.text(x, 140.0, 11.0, ") one box: ");
    s.text(x, 140.0, 11.0, "√");
    read_ticks(&mut s.pg.glyphs);
    let signs: String = s.pg.glyphs.iter().map(|g| g.ch).filter(|c| matches!(c, '✓' | '√')).collect();
    assert_eq!(signs, "✓√");
}

#[test]
fn groups_of_digits_keep_the_space_between_them() {
    let of = |t: &str| space_digits(t).unwrap_or_else(|| t.to_string());
    assert_eq!(of("$= 25 626 800$ m"), "$= 25\\,626\\,800$ m");
    assert_eq!(of("the value of $0.1101001 0101_2$."), "the value of $0.1101001\\ 0101_2$.");
    // (A script's own digit is none of the number's after it.)
    assert_eq!(of("$\\log_3 2x$"), "$\\log_3 2x$");
    assert_eq!(of("10 000 and $x$"), "10 000 and $x$");
}

// ── What a question asks to complete ────────────────────────────────────────

#[test]
fn a_gap_with_the_next_line_to_itself_ends_its_sentence() {
    let mut s = asked(&["Complete the sentence."]);
    s.text(75.0, 130.0, 11.0, "In the modern periodic table, the elements are arranged in order of");
    s.stroke(&[[75.0, 158.0], [400.0, 158.0]]);
    s.text(402.0, 156.0, 11.0, ".");
    let q = s.question(1);
    assert!(q.contains("are arranged in order of __________ ."), "{q}");
}

#[test]
fn the_bounds_of_a_length_to_write_in_are_shown() {
    let bounds = |task: &str| {
        let mut s = asked(&[task]);
        s.text(200.0, 150.0, 11.0, "........................ ≤ x < ........................");
        s.question(1)
    };
    let q = bounds("Complete this statement about the value of x.");
    assert!(q.contains("__________ $\\leq \\mathrm{x} <$ __________"), "{q}");
    assert!(!bounds("Work out the range of values of x.").contains("\\leq"));
}

#[test]
fn a_table_with_only_its_rows_named_is_a_table() {
    let mut s = asked(&["Complete the table to add the two numbers."]);
    let xs: Vec<f32> = (0..6).map(|k| 75.0 + 60.0 * k as f32).collect();
    grid(&mut s, &xs, 140.0, &[&["28", "", "", "", ""], &["115", "", "", "", ""], &["Carry", "", "", "", ""], &["Answer", "", "", "", ""]]);
    let q = s.question(1);
    assert!(q.contains("| Carry |  |  |  |  |"), "{q}");
}

#[test]
fn a_sum_whose_numbers_go_in_boxes_is_one_picture() {
    let sum = |task: &str| {
        let mut s = asked(&[task]);
        for (r, y) in [140.0, 180.0].into_iter().enumerate() {
            for k in 0..3 {
                let x = 120.0 + 110.0 * k as f32;
                s.frame(x, y, x + 60.0, y + 30.0);
                if k > 0 {
                    s.text(x - 28.0, y + 20.0, 11.0, "×");
                }
            }
            if r == 1 {
                s.text(136.0, y + 20.0, 11.0, "1024");
            }
        }
        s
    };
    let s = sum("Complete the expression to show the size of the file.");
    assert!(holds(&s.drawn(), [120.0, 140.0, 400.0, 210.0]), "{:?}", s.drawn());
    assert!(!s.lines().iter().any(|l| l.contains("1024")), "{:?}", s.lines());
    let s = sum("Describe how the size of the file is found.");
    assert!(completion_tasks(&s.pg, &layout_page(&s.pg).lines, &[], &[], &[]).is_empty());
}

#[test]
fn the_numbers_missing_from_a_formula_are_shown() {
    let mut s = asked(&["Complete the equation."]);
    let x = s.text(100.0, 140.0, 12.0, "A → B + C");
    s.text(x + 18.0, 140.0, 12.0, "H");
    s.stroke(&[[x + 1.0, 143.0], [x + 13.0, 143.0]]);
    add_script_blanks(&mut s.pg);
    assert!(s.pg.glyphs.iter().any(|g| g.ch == '□' && g.size < 12.0) && s.pg.rules.is_empty());
}

#[test]
fn a_small_ring_raised_beside_a_number_is_a_degree() {
    let mut s = Sheet::new();
    let x = s.text(100.0, 140.0, 12.0, "at 30");
    s.glyph('◦', x, 136.0, 8.0);
    s.glyph('◦', 300.0, 140.0, 12.0);
    raise_ring_degrees(&mut s.pg.glyphs);
    let rings: String = s.pg.glyphs.iter().map(|g| g.ch).filter(|c| matches!(c, '°' | '◦')).collect();
    assert_eq!(rings, "°◦");
}

#[test]
fn sums_of_money_are_text() {
    let of = |t: &str| amounts_as_text(t).unwrap_or_else(|| t.to_string());
    assert_eq!(of("$\\text{£}0.80 = \\$1$"), "£0.80 = \\$1");
    assert_eq!(of("Salario: $\\$500 + \\$117$ al mes"), "Salario: \\$500 + \\$117 al mes");
    // A formula stays one, its dollar spelt so that it does not close it.
    assert_eq!(of("$C = \\$5n$"), "$C = \\text{\\textdollar}5n$");
    assert_eq!(of("a cost of \\$5 for $n$ items"), "a cost of \\$5 for $n$ items");
}

#[test]
fn a_formula_to_complete_keeps_its_blanks() {
    let formula = |second: bool| {
        let mut s = asked(&["Complete the molecular formula of the molecule."]);
        let x = s.text(75.0, 150.0, 12.0, "Molecular formula = C");
        s.stroke(&[[x + 1.0, 153.0], [x + 13.0, 153.0]]);
        let x = s.text(x + 18.0, 150.0, 12.0, "H");
        if second {
            s.stroke(&[[x + 1.0, 153.0], [x + 13.0, 153.0]]);
        }
        add_script_blanks(&mut s.pg);
        s.question(1)
    };
    let q = formula(true);
    assert!(q.contains("{C}_{\\square}") && q.contains("{H}_{\\square}"), "{q}");
    // Typed as underscores, they are the same.
    let mut s = asked(&["Complete the molecular formula of the molecule."]);
    s.text(75.0, 150.0, 12.0, "Molecular formula = C__ H__");
    add_script_blanks(&mut s.pg);
    let q = s.question(1);
    assert!(q.contains("{C}_{\\square}") && q.contains("{H}_{\\square}"), "{q}");
    // (One rule beside a letter is any rule.)
    assert!(!formula(false).contains("square"));
}

#[test]
fn an_interval_to_complete_may_name_its_unit() {
    for (bounds, card) in [("......... ≤ t < .........", "$\\leq \\mathrm{t} <$ __________"), ("......... ≤ m < ......... kg", "$\\leq \\mathrm{m} <$ __________ kg"), ("......... > n ≥ .........", "$> \\mathrm{n} \\geq$ __________")] {
        let mut s = asked(&["Complete the error interval."]);
        s.text(200.0, 150.0, 11.0, &bounds.replace(".........", "........................"));
        let q = s.question(1);
        assert!(q.contains(&format!("__________ {card}")), "{q}");
    }
}

#[test]
fn the_start_of_a_configuration_to_complete_is_shown() {
    let mut s = asked(&["Complete the electronic configuration of the chloride ion."]);
    let x = s.text(75.0, 150.0, 11.0, "1s");
    s.text(x + 1.0, 146.0, 7.0, "2");
    s.text(x + 8.0, 150.0, 11.0, " ............................................................");
    let q = s.question(1);
    assert!(q.contains("1") && q.contains("s}^{2}") && q.contains("....."), "{q}");
}

#[test]
fn a_row_of_boxes_to_put_in_order_is_a_picture() {
    let row = |task: &str| {
        let mut s = asked(&[task]);
        s.text(160.0, 140.0, 11.0, "softest");
        s.text(330.0, 140.0, 11.0, "hardest");
        let xs: Vec<f32> = (0..6).map(|k| 150.0 + 42.0 * k as f32).collect();
        for w in xs.windows(2) {
            s.stroke(&[[w[0], 155.0], [w[1], 155.0]]);
            s.stroke(&[[w[0], 197.0], [w[1], 197.0]]);
        }
        for x in &xs {
            s.stroke(&[[*x, 155.0], [*x, 197.0]]);
        }
        s.text(166.0, 180.0, 11.0, "D");
        s.text(334.0, 180.0, 11.0, "C");
        s
    };
    let s = row("Complete the order of hardness of the samples, from softest to hardest.");
    assert!(holds(&s.drawn(), [150.0, 132.0, 360.0, 197.0]), "{:?}", s.drawn());
    assert!(!s.lines().iter().any(|l| l.contains('D') && l.contains('C')), "{:?}", s.lines());
}

#[test]
fn a_table_whose_last_column_names_its_rows_is_a_table() {
    let mut s = asked(&["Complete the table to show the effect of each shift."]);
    let xs: Vec<f32> = (0..7).map(|k| 75.0 + 60.0 * k as f32).collect();
    grid(&mut s, &xs, 140.0, &[&["", "", "", "", "", "Start"], &["", "", "", "", "", "Shift 1"], &["", "", "", "", "", "Shift 2"]]);
    let q = s.question(1);
    assert!(q.contains("|  |  |  |  |  | Shift 1 |"), "{q}");
}

#[test]
fn a_grid_with_a_few_words_in_it_is_no_table() {
    let xs: Vec<f32> = (0..6).map(|k| 75.0 + 60.0 * k as f32).collect();
    // Two of its four rows are named, and then one word stands inside it.
    for cells in [
        [["Start", "", "", "", ""], ["", "", "", "", ""], ["Finish", "", "", "", ""], ["", "", "", "", ""]],
        [["", "", "", "", ""], ["", "", "Start", "", ""], ["", "", "", "", ""], ["", "", "", "", ""]],
    ] {
        let mut s = asked(&["The grid shows where a counter starts."]);
        let rows: Vec<&[&str]> = cells.iter().map(|row| &row[..]).collect();
        grid(&mut s, &xs, 140.0, &rows);
        let q = s.question(1);
        assert!(!q.contains("| ---"), "{q}");
    }
}

#[test]
fn a_letter_before_an_answer_line_is_no_text_to_complete() {
    let mut s = asked(&["Name the parts A and B of the cell. Choose your answers from the box."]);
    for (k, letter) in ["A", "B"].into_iter().enumerate() {
        s.text(75.0, 150.0 + 26.0 * k as f32, 11.0, &format!("{letter} ........................................"));
    }
    let q = s.question(1);
    assert!(!q.contains("....") && !q.contains("__"), "{q}");
}

#[test]
fn a_thin_gap_between_groups_of_digits_is_a_space() {
    let number = |gap: f32, groups: &[&str]| {
        let mut s = asked(&["The number of people who live in the area was counted."]);
        let mut x = 75.0;
        for group in groups {
            x = s.text(x, 150.0, 11.0, group) + gap;
        }
        let spaces = digit_group_spaces(&s.pg.glyphs);
        s.pg.spaces.extend(spaces);
        s.question(1)
    };
    assert!(number(1.2, &["2", "869", "673"]).contains("2 869 673"), "{}", number(1.2, &["2", "869", "673"]));
    // Digits set apart another way are one number, or no number at all.
    assert!(number(0.1, &["2", "869", "673"]).contains("2869673"));
    assert!(number(1.2, &["28", "69"]).contains("2869"));
    // A decimal point may be drawn after the digits it stands between.
    let mut s = asked(&["Round the number."]);
    let x = s.text(75.0, 150.0, 11.0, "9");
    let end = s.text(x + 3.1, 150.0, 11.0, "975");
    assert_eq!(digit_group_spaces(&s.pg.glyphs).len(), 1, "{end}");
    s.text(x, 150.0, 11.0, ".");
    assert!(digit_group_spaces(&s.pg.glyphs).is_empty());
}

#[test]
fn a_dollar_in_code_opens_no_maths() {
    assert_eq!(space_digits("Type `$x = 10 000` or `$y`."), None);
    assert_eq!(space_digits("Type `$x` for $10 000$.").as_deref(), Some("Type `$x` for $10\\,000$."));
}

#[test]
fn a_table_with_one_row_to_fill_in_is_a_table() {
    let mut s = asked(&["Complete the table by naming one type of test."]);
    grid(&mut s, &[75.0, 220.0, 480.0], 140.0, &[&["Test type", "Description"], &["", ""]]);
    let q = s.question(1);
    assert!(q.contains("| Test type | Description |\n| --- | --- |\n|  |  |"), "{q}");
}

#[test]
fn a_gap_inside_a_pair_of_coordinates_is_shown() {
    let mut s = asked(&["Complete the coordinates of C and D."]);
    s.text(200.0, 150.0, 11.0, "C ( 0 ,");
    s.stroke(&[[245.0, 152.0], [300.0, 152.0]]);
    s.text(306.0, 150.0, 11.0, ")");
    let q = s.question(1);
    assert!(q.contains("__________ )"), "{q}");
}

#[test]
fn boxes_joined_by_a_reaction_arrow_are_one_picture() {
    let mut s = asked(&["Complete the boxes below to show the reactants and products."]);
    for k in 0..3 {
        let x = 75.0 + 160.0 * k as f32;
        s.frame(x, 140.0, x + 120.0, 175.0);
        if k > 0 {
            s.text(x - 25.0, 162.0, 11.0, if k == 1 { "+" } else { "→" });
        }
    }
    assert!(holds(&s.drawn(), [75.0, 140.0, 515.0, 175.0]), "{:?}", s.drawn());
}

#[test]
fn one_line_between_its_labels_is_a_drawing_to_complete() {
    let surface = |task: &str, label: &str| {
        let mut s = asked(&[task]);
        s.text(260.0, 170.0, 11.0, "air");
        s.stroke(&[[150.0, 180.0], [420.0, 180.0]]);
        s.text(255.0, 200.0, 11.0, label);
        holds(&s.drawn(), [150.0, 165.0, 420.0, 200.0])
    };
    let task = "Complete the diagram to show how the molecules line up.";
    assert!(surface(task, "water"));
    assert!(!surface("Describe how the molecules line up.", "water"));
    assert!(!surface(task, "The water is cold and still here."));
}

#[test]
fn a_gap_under_a_sentence_that_stands_beside_its_number_is_its_end() {
    let mut s = Sheet::new();
    s.faced(50.0, 80.0, 11.0, "Arial-BoldMT", false, true, "1");
    s.text(110.0, 80.0, 11.0, "Look at the periodic table and complete the sentence.");
    s.text(60.0, 110.0, 11.0, "(a)");
    s.text(110.0, 110.0, 11.0, "The elements are arranged in order of");
    s.stroke(&[[110.0, 138.0], [400.0, 138.0]]);
    s.text(402.0, 136.0, 11.0, ".");
    let q = s.question(1);
    assert!(q.contains("in order of __________ ."), "{q}");
}

#[test]
fn signs_of_other_fonts_are_their_own_sign() {
    for (ch, tex) in [('∆', "\\Delta"), ('⏐', "|"), ('│', "|"), ('〈', "\\langle"), ('〉', "\\rangle"), ('½', "\\frac{1}{2}"), ('¾', "\\frac{3}{4}"), ('ө', "\\ominus")] {
        let mut s = Sheet::new();
        s.glyph(ch, 100.0, 100.0, 11.0);
        assert_eq!(latex_glyph(&s.pg.glyphs[0]), tex, "{ch}");
    }
    // (ΔH⦵ before its dots is a label of answer space.)
    assert_eq!(answer_space_words("$\\Delta H^{\\ominus}$ ="), Some(["Δ", "H⦵", "="].map(String::from).to_vec()));
}

#[test]
fn a_dollar_in_a_program_is_the_programs() {
    let code = "```\nprint(\"$\" + a + \"\\$\" + b + \"$\")\n```";
    assert_eq!(amounts_as_text(code), None);
    // (A sum that starts with its sign stays maths: the app would read a
    // list from "+ £3.20".)
    assert_eq!(amounts_as_text("$+ \\text{£}3.20$"), None);
}

// ── Bold and italics ────────────────────────────────────────────────────────

#[test]
fn a_bold_letter_after_a_part_label_is_a_letter_of_the_text() {
    let mut s = asked(&["(a) The diagram shows a pump in the membrane of a cell.", ""]);
    let mut x = 75.0;
    for (bold, t) in [(false, "(b) "), (true, "X "), (false, "and "), (true, "Y "), (false, "represent two forms of a proton donor.")] {
        x = s.faced(x, 94.0, 11.0, if bold { "Arial-BoldMT" } else { TEXT }, false, bold, t);
    }
    let pages = layout_document(vec![s.pg.clone()]);
    let q = &build_layout_map(&pages).questions[0];
    let text = crate::emphasis::apply(&question_body(&pages, q).text, &crate::emphasis::question_letters(&pages, q));
    assert!(text.contains("(b) **X** and **Y** represent two forms"), "{text}");
}
