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

/// Edexcel A Biology Jun 2018 P1 Q8: the names under the bars stand up, the
/// scale's values are upright.
#[test]
fn a_chart_with_upright_values_is_upright() {
    let sideways = (0..60).map(|k| ([40.0 + 12.0 * (k / 12) as f32, 60.0 + 7.0 * (k % 12) as f32], 1)).collect();
    let value = |k: usize| TextRun { rect: [10.0, 20.0 * k as f32 + 5.0, 25.0, 20.0 * k as f32 + 15.0], chars: 2, furniture: None, line: None, prose: false, letter: None };
    let mut lp = LayoutPage { sideways, ..Default::default() };
    assert_eq!(turned_print(&lp, &[0.0, 0.0, 200.0, 200.0]), 1);
    lp.runs = (0..5).map(value).collect();
    lp.upright_digits = (0..5).map(|k| [17.0, 20.0 * k as f32 + 10.0]).collect();
    assert_eq!(turned_print(&lp, &[0.0, 0.0, 200.0, 200.0]), 0);
    // (Values set sideways with the rest of it: Edexcel A Geography Jun 2022.)
    lp.sideways.extend((0..5).map(|k| ([17.0, 20.0 * k as f32 + 10.0], 1)));
    lp.upright_digits.clear();
    assert_eq!(turned_print(&lp, &[0.0, 0.0, 200.0, 200.0]), 1);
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
    // (Its middle on a line of its own, a capital in it, and another address
    // under it: English Language Edexcel Jun 2021.)
    assert!(crate::flow::runs_tight("blog/2021/country-spotlight-angolas-commitment-to-public-debt-", "management, and more"));
    assert!(crate::flow::runs_tight("https://legacy.nimbios.org/index.htm#:~:text=", "Interpretation%3A%20In%20general"));
    assert!(!crate::flow::runs_tight("Text A: https://tours.example.com/biography-and-cv/", "Text B: https://www.youtube.com/watch"));
    assert!(!crate::flow::runs_tight("Play-safe strategy for Xander is ______________________________", "Play-safe strategy for Yvonne is"));
    // However short the line it is broken in, and what it goes on with is no
    // formula (Edexcel IAL Economics Jan 2018 U3 Q6).
    let mut s = asked(&["The number of people who use the network rose in each of the last four years of the study.", "", "", "What is meant by the term network?"]);
    s.text(75.0, 100.0, 8.0, "(Source: http://www.ft.com/cms/s/0/b0bd4680-d0c8-11e4-982a-");
    s.text(75.0, 110.0, 8.0, "00144feab7de.html?ftcamp=published_links&x=2)");
    let q = s.question(1);
    assert!(q.contains(r"11e4-982a-00144feab7de.html?ftcamp=published\_links") || q.contains("11e4-982a-00144feab7de.html?ftcamp=published_links"), "{q}");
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
    // (What to choose from is shown, with the words over its boxes.)
    let s = two_questions(&["What is a contract?"], &["You need to answer question 2 about one of these products.", "You must tick one box below to indicate your chosen product.", "Product 1: Cube seat"], "Describe how it is made.");
    assert!(s.question(2).contains("You must tick one box below to indicate your chosen product.\nProduct 1"), "{}", s.question(2));
    let mut s = asked(&["Evaluate the use of screening to prevent injuries in elite rugby."]);
    s.frame(75.0, 110.0, 520.0, 300.0);
    s.text(80.0, 124.0, 11.0, "You may use this space to plan your answer.");
    assert!(!s.question(1).contains("plan your answer") && s.drawn().is_empty(), "{} {:?}", s.question(1), s.drawn());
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
    // The distances between places A to D are no options (OCR MEI Further Jun
    // 2019 Q3).
    let mut s = asked(&["The table shows the distance between each pair of vertices."]);
    grid(&mut s, &[80.0, 120.0, 160.0, 200.0, 240.0, 280.0], 120.0, &[&["", "A", "B", "C", "D"], &["A", "", "5", "8", "16"], &["B", "5", "", "2", ""], &["C", "8", "2", "", "8"], &["D", "16", "", "8", ""]]);
    let q = s.question(1);
    assert!(q.contains("|  | A | B | C | D |") && q.contains("| D | 16 |  | 8 |"), "{q}");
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
    let s = page(["[2]", "[4]"], &["[Gesamtpunktzahl: 6]", "[PAUSE]"]);
    let pages = layout_document(vec![s.pg.clone()]);
    let last = question_body(&pages, &build_layout_map(&pages).questions[1]);
    assert!(last.footer_marks.is_none() && last.text.trim_end().ends_with("[4]"), "{last:?}");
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
    assert!(completion_tasks(&s.pg, &layout_page(&s.pg).lines, &[], &[], &[], &[]).is_empty());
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
        // (Each side a line of its own, as Eduqas Biology Jun 2023 C1 has it.)
        for (a, z) in [([x, 140.0], [x + 120.0, 140.0]), ([x, 175.0], [x + 120.0, 175.0]), ([x, 140.5], [x, 174.5]), ([x + 120.0, 140.5], [x + 120.0, 174.5])] {
            s.stroke(&[a, z]);
        }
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

// ── Tables whose names stand outside them, and choices ──────────────────────

/// Paint a box in one colour, with a line round it.
fn painted(s: &mut Sheet, b: [f32; 4], colour: [u8; 3]) {
    s.frame(b[0], b[1], b[2], b[3]);
    s.pg.paths.last_mut().unwrap().filled = true;
    let k = s.pg.paths.len() - 1;
    s.pg.fills.insert(k, colour);
}

#[test]
fn the_names_of_a_tables_two_sides_go_into_it() {
    let matrix = |over: &str, beside: &str| {
        let mut s = asked(&["The game is shown by the matrix below."]);
        s.text(265.0, 134.0, 11.0, over);
        s.text(100.0, 180.0, 11.0, beside);
        grid(&mut s, &[150.0, 220.0, 280.0, 340.0], 140.0, &[&["Strategy", "P", "Q"], &["A", "4", "1"], &["B", "2", "3"]]);
        s.question(1)
    };
    let q = matrix("Yvonne", "Xander");
    assert!(q.contains("|  |  | Yvonne ||\n| --- | --- | --- | --- |\n|  | Strategy | P | Q |\n| Xander | A | 4 | 1 |\n|  | B | 2 | 3 |"), "{q}");
    // (Nor does it matter that it takes two lines: "Second / card".)
    let mut s = asked(&["Complete the table to show the differences.", "", "", "", "", "", "", "", ""]);
    s.text(265.0, 134.0, 11.0, "First card");
    s.text(100.0, 172.0, 11.0, "Second");
    s.text(105.0, 185.0, 11.0, "card");
    grid(&mut s, &[150.0, 220.0, 280.0, 340.0], 140.0, &[&["Difference", "0", "2"], &["0", "", "2"], &["2", "2", ""]]);
    let q = s.question(1);
    assert!(q.contains("|  |  | First card ||") && q.contains("| Second card | 0 |  | 2 |"), "{q}");
    // (A sentence over a table is no name of its columns.)
    let q = matrix("See here.", "Xander");
    assert!(q.contains("See here.") && !q.contains("| See here"), "{q}");
}

#[test]
fn a_letter_beside_a_row_names_an_option_wherever_it_stands_in_it() {
    let mut s = asked(&["Which acid and base form each salt?"]);
    let y = 110.0;
    grid(&mut s, &[150.0, 280.0, 410.0], y, &[&["first salt", "second salt"], &["weak acid", "strong acid"], &["strong acid", "weak acid"], &["weak base", "strong base"], &["strong base", "weak base"]]);
    for (i, l) in ["A", "B", "C", "D"].iter().enumerate() {
        s.faced(130.0, y + 30.0 + 20.0 * i as f32, 11.0, "Arial-BoldMT", false, true, l);
    }
    let q = s.question(1);
    assert!(q.contains("A first salt: weak acid; second salt: strong acid\nB first salt: strong acid"), "{q}");
}

#[test]
fn entries_that_stand_in_the_columns_of_a_row_without_sides_are_one_to_a_column() {
    let table = |wide: bool| {
        let mut s = asked(&["The table shows some critical values."]);
        let xs = [100.0, 180.0, 240.0, 300.0, 360.0];
        for y in [110.0, 130.0, 150.0, 170.0] {
            s.stroke(&[[100.0, y], [360.0, y]]);
        }
        for x in xs {
            s.stroke(&[[x, 110.0], [x, if x == 100.0 || x == 180.0 || x == 360.0 { 170.0 } else { 130.0 }]]);
        }
        for (x, t) in xs.iter().zip(["degrees", "0.1", "0.05", "0.01"]) {
            s.text(x + 8.0, 124.0, 11.0, t);
        }
        for (y, row) in [(144.0, ["1", "2.71", "3.84", "6.64"]), (164.0, ["2", "4.61", "5.99", "9.21"])] {
            if wide {
                s.text(108.0, y, 11.0, row[0]);
                s.text(210.0, y, 11.0, "no value was found");
            } else {
                for (x, t) in xs.iter().zip(row) {
                    s.text(x + 8.0, y, 11.0, t);
                }
            }
        }
        s.question(1)
    };
    let q = table(false);
    assert!(q.contains("| 1 | 2.71 | 3.84 | 6.64 |"), "{q}");
    let q = table(true);
    assert!(q.contains("no value was found ||"), "{q}");
}

#[test]
fn a_cell_blacked_out_is_shown_so() {
    let mut s = asked(&["Complete the trace table."]);
    grid(&mut s, &[100.0, 160.0, 220.0, 280.0], 110.0, &[&["count", "total", "output"], &["1", "", ""], &["2", "", "5"]]);
    painted(&mut s, [160.0, 130.0, 220.0, 150.0], [35, 31, 32]);
    let q = s.question(1);
    assert!(q.contains("| 1 | ■ |  |") && q.contains("| 2 |  | 5 |"), "{q}");
}

#[test]
fn boxes_beside_answers_are_a_choice_and_the_samples_of_a_key_are_not() {
    let row = |colours: [[u8; 3]; 2]| {
        let mut s = asked(&["Which country has the larger share?"]);
        for (x, colour, t) in [(150.0, colours[0], "Germany"), (300.0, colours[1], "Portugal")] {
            painted(&mut s, [x, 121.0, x + 12.0, 133.0], colour);
            s.text(x + 16.0, 130.0, 11.0, t);
        }
        s.question(1)
    };
    let pale = [221, 221, 221];
    let q = row([pale, pale]);
    assert!(q.contains("☐ Germany\t☐ Portugal"), "{q}");
    let q = row([[109, 110, 113], [188, 190, 192]]);
    assert!(!q.contains('☐'), "{q}");
}

#[test]
fn the_box_of_the_next_questions_number_is_none_of_a_matching_tasks() {
    let mut s = Sheet::new();
    s.text(50.0, 80.0, 11.0, "1");
    s.text(110.0, 80.0, 11.0, "Draw one line from each letter to its name.");
    for (i, t) in ["Receptor", "Relay neurone", "Spinal cord"].iter().enumerate() {
        let y = 110.0 + 45.0 * i as f32;
        s.frame(150.0, y, 220.0, y + 24.0);
        s.text(180.0, y + 16.0, 11.0, ["A", "B", "C"][i]);
        s.frame(370.0, y, 480.0, y + 24.0);
        s.text(390.0, y + 16.0, 11.0, t);
    }
    // The next part's number stands in boxes in the margin.
    s.frame(46.0, 268.0, 82.0, 284.0);
    s.text(52.0, 280.0, 11.0, "2");
    s.text(110.0, 280.0, 11.0, "Which two human actions are reflexes?");
    let lines = s.lines();
    let lp = layout_page(&s.pg);
    let asked = lp.lines.iter().find(|l| l.text.contains("Which two human actions"));
    assert!(asked.is_some_and(|l| l.furniture.is_none()), "{lines:?} {:?}", lp.furniture.iter().map(|l| &l.text).collect::<Vec<_>>());
}

// ── Equations with gaps, and stops that stand off ───────────────────────────

#[test]
fn a_word_equation_to_complete_keeps_its_term_and_its_arrow() {
    let mut s = asked(&["Complete the word equation for this reaction.", "", "", "", ""]);
    s.text(80.0, 108.0, 11.0, "sulfuric");
    s.text(80.0, 121.0, 11.0, "acid");
    s.text(125.0, 114.5, 11.0, "+ .................................");
    s.arrow([236.0, 111.5], [248.0, 111.5]);
    s.text(262.0, 114.5, 11.0, "................................. + .................................");
    add_vector_arrows(&mut s.pg);
    let q = s.question(1).replace('$', "");
    assert!(q.contains("sulfuric acid +") && q.contains("\\rightarrow") && !q.contains("reaction.\nacid"), "{q}");
}

#[test]
fn arrows_in_one_column_are_their_equations_however_far_from_the_shorter_ones() {
    let mut s = asked(&["Which is the equation for respiration?", "", ""]);
    s.text(75.0, 94.0, 11.0, "glucose and oxygen and water");
    s.arrow([230.0, 91.0], [260.0, 91.0]);
    s.text(275.0, 94.0, 11.0, "carbon dioxide");
    s.text(75.0, 108.0, 11.0, "glucose and oxygen");
    s.arrow([230.0, 105.0], [260.0, 105.0]);
    s.text(275.0, 108.0, 11.0, "ethanol");
    add_vector_arrows(&mut s.pg);
    let arrows = s.pg.glyphs.iter().filter(|g| g.ch == '→').count();
    assert_eq!(arrows, 2, "{:?}", s.lines());
}

#[test]
fn the_gap_that_ends_a_sentence_can_stand_alone_under_it() {
    let mut s = asked(&["Complete the sentence below."]);
    s.text(75.0, 104.0, 11.0, "The movement of workers from their home to work is known as");
    s.text(75.0, 128.0, 11.0, "....................................................... .");
    let q = s.question(1);
    assert!(q.contains("is known as ....."), "{q}");
}

#[test]
fn a_stop_set_off_from_its_formula_ends_it() {
    let line = |x0: f32, x1: f32, base: f32, text: &str| LayoutLine { x0, x1, y0: base - 9.0, y1: base + 3.0, baseline: base, size: 11.0, text: text.into(), glyphs: Vec::new(), furniture: None, bold_lead: false, unplaced: 0, code: false, char_width: 0.0 };
    let mut lines = vec![line(75.0, 300.0, 80.0, "Show that"), line(349.0, 536.0, 102.0, ".\t[6]"), line(292.0, 344.0, 106.0, "$\\mu = \\frac{1}{2}$")];
    seat_loose_stops(&mut lines);
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Show that", "$\\mu = \\frac{1}{2}$.\t[6]"]);
}

#[test]
fn two_captions_side_by_side_run_on_each_in_its_column() {
    let mut s = asked(&["Study the two maps below.", "", "", "", ""]);
    for (x, t) in [(80.0, "Map 2.1a: Population density in Great"), (330.0, "Map 2.1b: Light emitted from the surface")] {
        s.text(x, 110.0, 11.0, t);
    }
    s.text(80.0, 122.0, 11.0, "Britain");
    s.text(330.0, 122.0, 11.0, "of Great Britain (seen at night)");
    let q = s.question(1);
    assert!(q.contains("density in Great Britain\tMap 2.1b: Light emitted from the surface of Great Britain"), "{q}");
}

/// Economics Eduqas Jun 2022 C2 Figure 5: a heading to each of two charts, on
/// three lines and on two.
#[test]
fn two_headings_side_by_side_read_on_each_in_its_column() {
    let mut s = asked(&["Study the two charts below.", "", "", "", "", "", ""]);
    for (k, (a, b)) in [("QE effects: those on lower incomes", "... but wealthier households saw"), ("saw a bigger proportional rise in", "much larger cash gains"), ("net wealth ...", "")].into_iter().enumerate() {
        s.text(82.0, 112.0 + 13.0 * k as f32, 11.0, a);
        s.text(360.0, 112.0 + 13.0 * k as f32, 11.0, b);
    }
    s.text(82.0, 155.0, 11.0, "Average effect of the changes in policy on net wealth, 2007 to 2014");
    let q = s.question(1);
    assert!(q.contains("those on lower incomes saw a bigger proportional rise in net wealth ...\t... but wealthier households saw much larger cash gains"), "{q}");
    // Two captions, their later lines hung under the first one's words (AQA
    // Economics Jun 2021).
    let mut s = asked(&["Study the figures and then answer all parts.", "", "", "", "", "", ""]);
    for (x, y, t) in [
        (75.0, 112.0, "Figure 1: Annual average yields on long-term"),
        (345.0, 112.0, "Figure 2: Selected statistics for Greece"),
        (126.0, 124.6, "bonds, Greece and the UK, selected"),
        (396.0, 124.6, "and the UK, 2012"),
        (126.0, 137.2, "years, 2007 to 2019"),
    ] {
        s.text(x, y, 11.0, t);
    }
    let q = s.question(1);
    assert!(q.contains("on long-term bonds, Greece and the UK, selected years, 2007 to 2019\tFigure 2: Selected statistics for Greece and the UK, 2012"), "{q}");
}

// ── Sentences and paragraphs ────────────────────────────────────────────────

#[test]
fn a_name_broken_at_the_end_of_a_line_is_one() {
    let s = asked(&[
        "The council of a small coastal town wants to know whether visitors would use a new",
        "footpath along the harbour wall, and has asked a sample of visitors to fill in a short",
        "questionnaire about it.",
        "",
        "Explain two effects of the policy of peaceful co-existence of both sides on the Cold",
        "War in the 1950s.",
    ]);
    let q = s.question(1);
    assert!(q.contains("on the Cold War in the 1950s."), "{q}");
    // (A new statement after a line without a stop is its own.)
    let s = asked(&[
        "The council of a small coastal town wants to know whether visitors would use a new",
        "footpath along the harbour wall, and has asked a sample of visitors to fill in a short",
        "questionnaire about it.",
        "",
        "The energy that a child of ten needs in one day of games and of lessons is 8100 kJ",
        "The meal gives half of it.",
    ]);
    let q = s.question(1);
    assert!(q.contains("8100 kJ\nThe meal"), "{q}");
}

#[test]
fn paragraphs_set_apart_on_the_page_stay_apart() {
    let mut s = Sheet::new();
    s.faced(50.0, 80.0, 11.0, "Arial-BoldMT", false, true, "1");
    let mut y = 80.0;
    for (i, t) in [
        "The council of a small coastal town wants to know whether visitors would use a new",
        "footpath along the harbour wall, and has asked a sample of them about it.",
        "It then built the footpath along the wall with the money that it had saved for some",
        "years, and it has been in use since then.",
    ].iter().enumerate() {
        y += if i == 0 { 0.0 } else if i == 2 { 26.0 } else { 14.0 };
        s.text(75.0, y, 11.0, t);
    }
    s.faced(520.0, y + 20.0, 11.0, "Arial-BoldMT", false, true, "[2]");
    let q = s.question(1);
    assert!(q.contains("about it.\n\nIt then built"), "{q}");
}

#[test]
fn a_range_is_text_and_a_sum_is_maths() {
    let text = |t: &str| hyphens_as_text(t, &[]).unwrap_or_else(|| t.to_string());
    assert_eq!(text("Read the scale marked with a range of $0 - 6$ N on the meter."), "Read the scale marked with a range of 0–6 N on the meter.");
    assert_eq!(text("| Age | $16 - 20$ |"), "| Age | 16–20 |");
    assert_eq!(text("Draw the line on the $y-\\text{axis}$ of the graph."), "Draw the line on the $y$-axis of the graph.");
    for sum in ["Work out the value of the sum $3 - 7$ here.", "$2 - 5$", "The four of them share what is left of $9 - 4$ pounds."] {
        assert_eq!(text(sum), sum);
    }
}

#[test]
fn a_passage_to_complete_reads_on_over_its_wide_lines() {
    let mut s = asked(&["Complete the passage by writing a suitable word in each space.", "", "", "", "", "", "", "", ""]);
    for (i, t) in ["The male gamete is held in the .................................... grains. These grains", "are released from the .................................... , at the top of the filament.", "Grains need to land on the .................................... of the flower."].iter().enumerate() {
        s.text(75.0, 110.0 + 38.0 * i as f32, 11.0, t);
    }
    let q = s.question(1);
    assert!(q.contains("These grains are released from") && q.contains("filament.\nGrains need"), "{q}");
}

#[test]
fn a_note_in_brackets_closes_its_sentence_in_bold_too() {
    let mut s = asked(&["Read the text. For each of the questions mark your answer with a cross in the right box", "", "The text is short."]);
    s.faced(75.0, 94.0, 11.0, "Arial-BoldMT", false, true, "(A–C).");
    let q = s.question(1);
    assert!(q.contains("in the right box (A–C).") || q.contains("in the right box **(A–C)**."), "{q}");
}

// ── Programs, signs and letters ─────────────────────────────────────────────

#[test]
fn an_allocation_beside_a_program_is_not_of_the_program() {
    let mut s = asked(&["Complete the program."]);
    for (y, t) in [(110.0, "x = 12"), (124.0, "while x > 2:"), (138.0, "    print(x)")] {
        let from = s.pg.glyphs.len();
        let mut x = 100.0;
        for ch in t.chars() {
            if ch != ' ' {
                s.glyph(ch, x, y, 10.0);
                let g = s.last();
                (g.mono, g.ox, g.x0, g.x1, g.lx0, g.lx1) = (true, x, x + 0.5, x + 5.5, x, x + 6.0);
            }
            x += 6.0;
        }
        for g in &mut s.pg.glyphs[from..] {
            g.font = "CourierNewPSMT".into();
        }
    }
    s.faced(500.0, 124.0, 11.0, "Arial-BoldMT", false, true, "[1]");
    let lines = s.lines();
    assert!(lines.iter().any(|l| l == "[1]") && !lines.iter().any(|l| l.contains("while") && l.contains("[1]")), "{lines:?}");
}

#[test]
fn a_number_whose_digits_stand_in_two_boxes_is_one_number() {
    let mut s = Sheet::new();
    let mut x = s.text(75.0, 100.0, 11.0, "Answer question ");
    let from = x;
    s.text(x + 5.0, 100.0, 11.0, "1");
    s.text(x + 21.0, 100.0, 11.0, "2");
    s.frame(x, 88.0, x + 16.0, 104.0);
    s.frame(x + 16.0, 88.0, x + 32.0, 104.0);
    x += 38.0;
    s.text(x, 100.0, 11.0, "now.");
    join_boxed_pairs(&mut s.pg);
    let text = s.lines().join(" ");
    assert!(text.contains("question 12 now"), "{from} {text}");
}

#[test]
fn the_letters_a_question_asks_about_stay_before_their_gaps() {
    let page = |above: &str| {
        let mut s = asked(&[above, "", "", "", "", ""]);
        for (i, l) in ["P", "Q", "R"].iter().enumerate() {
            s.text(75.0, 104.0 + 20.0 * i as f32, 11.0, &format!("{l} ................................................"));
        }
        s.question(1)
    };
    let q = page("Identify the stages of the cell cycle shown by:");
    assert!(q.contains("shown by:\nP\nQ\nR"), "{q}");
    let q = page("Name the three stages of the cell cycle.");
    assert!(!q.contains("\nP"), "{q}");
}

#[test]
fn a_key_of_signs_is_a_table() {
    let mut s = asked(&["Read the transcript of a talk.", "KEY TO TRANSCRIPTION", "", "", "", ""]);
    for (i, (sign, meaning)) in [("//", "overlap"), ("(.)", "micropause"), ("(2)", "pause of two seconds"), ("=", "latched talk")].iter().enumerate() {
        s.text(75.0, 114.0 + 14.0 * i as f32, 11.0, sign);
        s.text(160.0, 114.0 + 14.0 * i as f32, 11.0, meaning);
    }
    let q = s.question(1);
    assert!(q.contains("| // | overlap |\n| (.) | micropause |"), "{q}");
}

#[test]
fn points_to_construct_from_are_a_drawing() {
    let page = |dots: bool| {
        let mut s = asked(&["Draw the points that are the same distance from A and B."]);
        for (x, l) in [(180.0, "A"), (330.0, "B")] {
            s.text(x, 150.0, 11.0, l);
            if dots {
                s.frame(x + 2.0, 158.0, x + 5.0, 161.0);
            }
        }
        holds(&s.drawn(), [180.0, 142.0, 337.0, 161.0])
    };
    assert!(page(true));
    assert!(!page(false));
}

#[test]
fn the_same_page_is_always_read_the_same() {
    // (The two lines start equally often: whichever a map lists first.)
    let read = || {
        let mut s = asked(&["The number of people who live in the area was counted."]);
        s.text(75.0, 150.0, 11.0, "2 people were asked.");
        s.question(1)
    };
    let first = read();
    assert!(first.contains("2 people were asked."), "{first}");
    assert!((0..60).all(|_| read() == first));
}

// ── What goes with a question, and what with a picture ──────────────────────

#[test]
fn the_name_of_a_figure_is_no_title_of_the_other_alternatives() {
    let mut s = Sheet::new();
    let bold = |s: &mut Sheet, x: f32, y: f32, t: &str| s.faced(x, y, 11.0, "Arial-BoldMT", false, true, t);
    bold(&mut s, 50.0, 80.0, "1.");
    s.text(75.0, 80.0, 11.0, "Explain two causes of the storm.");
    bold(&mut s, 520.0, 80.0, "[5]");
    bold(&mut s, 50.0, 120.0, "Figure 2: Rain in the summer of 1976 as a percentage of the");
    bold(&mut s, 50.0, 132.0, "usual summer rainfall");
    bar_chart(&mut s, 200.0, 260.0);
    bold(&mut s, 50.0, 300.0, "2.");
    s.text(75.0, 300.0, 11.0, "Use Figure 2 to describe the rain of that summer.");
    bold(&mut s, 520.0, 300.0, "[5]");
    bold(&mut s, 50.0, 330.0, "Either");
    bold(&mut s, 50.0, 350.0, "3.");
    s.text(75.0, 350.0, 11.0, "To what extent can the stores of water be restored?");
    bold(&mut s, 520.0, 350.0, "[20]");
    bold(&mut s, 50.0, 380.0, "Or");
    bold(&mut s, 50.0, 400.0, "4.");
    s.text(75.0, 400.0, 11.0, "To what extent does warmer air make water flow faster?");
    bold(&mut s, 520.0, 400.0, "[20]");
    assert!(s.question(2).contains("Figure 2: Rain"), "{}", s.question(2));
    assert!(!s.question(3).contains("Figure 2") && !s.question(3).contains("usual summer"), "{}", s.question(3));
    assert!(!s.question(4).contains("Figure 2") && !s.question(4).contains("usual summer"), "{}", s.question(4));
}

#[test]
fn a_key_in_one_line_under_the_scale_is_of_its_chart() {
    let mut s = Sheet::new();
    s.text(75.0, 170.0, 11.0, "The chart shows the exports of each region.");
    bar_chart(&mut s, 200.0, 300.0);
    s.text(200.0, 314.0, 11.0, "0");
    s.text(260.0, 314.0, 11.0, "50");
    s.text(318.0, 314.0, 11.0, "100");
    s.text(255.0, 332.0, 11.0, "(%)");
    for (x, colour, t) in [(190.0, [109, 110, 113], "Intra-region"), (280.0, [188, 190, 192], "Extra-region")] {
        painted(&mut s, [x, 344.0, x + 14.0, 358.0], colour);
        s.text(x + 18.0, 355.0, 11.0, t);
    }
    let lines = s.lines();
    let lp = layout_page(&s.pg);
    assert!(!lines.iter().any(|l| l.contains("Intra")), "{lines:?} {:?}", lp.figures);
    assert!(lp.figures.iter().any(|r| r[0] <= 191.0 && r[3] >= 354.0), "{:?}", lp.figures);
}

#[test]
fn a_key_of_years_is_of_its_chart_where_each_has_its_colour() {
    // "■ 2018  ■ 2019" (Business Edexcel GCSE P2 2023 Q7).
    let page = |second: [u8; 3]| {
        let mut s = Sheet::new();
        s.text(75.0, 170.0, 11.0, "The chart shows the exports of each region.");
        bar_chart(&mut s, 200.0, 300.0);
        s.text(200.0, 314.0, 11.0, "Sony");
        s.text(300.0, 314.0, 11.0, "Others");
        for (x, colour, t) in [(210.0, [88, 89, 91], "2018"), (280.0, second, "2019")] {
            painted(&mut s, [x, 334.0, x + 14.0, 348.0], colour);
            s.text(x + 18.0, 345.0, 11.0, t);
        }
        s
    };
    let s = page([167, 169, 172]);
    let lp = layout_page(&s.pg);
    assert!(!s.lines().iter().any(|l| l.contains("2018")), "{:?}", s.lines());
    assert!(lp.figures.iter().any(|r| r[1] <= 212.0 && r[3] >= 345.0), "{:?}", lp.figures);
    // Two boxes alike name nothing.
    let s = page([88, 89, 91]);
    assert!(s.lines().iter().any(|l| l.contains("2018")), "{:?}", s.lines());
}

#[test]
fn a_catalyst_over_an_arrow_is_on_it() {
    let mut s = asked(&["The equation for the reaction is shown.", "", "", "", "What is the catalyst?"]);
    let end = s.text(120.0, 116.0, 11.0, "phenol + oxygen");
    s.glyph('→', end + 8.0, 116.0, 11.0);
    s.text(end + 30.0, 116.0, 11.0, "brown pigment");
    s.text(end + 2.0, 104.0, 11.0, "PPO");
    let q = s.question(1);
    assert!(q.contains(r"\xrightarrow{\text{PPO}}") && !q.contains("\nPPO"), "{q}");
}

#[test]
fn the_numbers_of_a_nucleus_stand_before_it_when_set_far_from_its_line() {
    let mut s = asked(&["The equation for this process is:", "", "", "", "", "What is X?"]);
    let mut x = 150.0;
    for (up, low, name) in [("2", "1", "H"), ("3", "1", "H"), ("4", "2", "He")] {
        s.faced(x, 105.0, 11.1, "TimesNewRomanPSMT", false, false, up);
        s.faced(x, 123.3, 11.1, "TimesNewRomanPSMT", false, false, low);
        let end = s.faced(x + 7.0, 114.0, 12.1, "TimesNewRomanPSMT", false, false, name);
        x = end + 26.0;
        if name != "He" {
            s.text(end + 8.0, 114.0, 12.1, if low == "1" && up == "2" { "+" } else { "=" });
        }
    }
    let q = s.question(1);
    assert!(q.contains(r"{}^{2}_{1}") && q.contains(r"{}^{4}_{2}") && !q.contains("\n2"), "{q}");
}

#[test]
fn a_large_sign_does_not_loosen_its_lines_subscripts() {
    let mut s = asked(&["The compounds react as shown.", "", "", "What is formed?"]);
    let mut x = s.text(120.0, 110.0, 11.0, "CH");
    s.text(x, 111.5, 7.0, "3");
    x = s.text(x + 4.0, 110.0, 11.0, "COOH");
    s.glyph('⇌', x + 8.0, 110.0, 16.0);
    x = s.text(x + 34.0, 110.0, 11.0, "C");
    s.text(x, 111.5, 7.0, "6");
    s.text(x + 4.0, 110.0, 11.0, "H");
    let q = s.question(1);
    assert!(q.contains("_3") && q.contains("_6"), "{q}");
}

#[test]
fn a_molecule_whose_bonds_are_one_path_is_a_picture() {
    let mut s = Sheet::new();
    for (x, y, t) in [(251.7, 136.0, "H"), (310.6, 136.0, "CH"), (271.6, 154.2, "C"), (293.8, 154.2, "C"), (251.7, 172.9, "H"), (311.4, 172.9, "H")] {
        s.text(x, y, 12.0, t);
    }
    let bonds = [[[291.3, 148.4], [280.3, 148.4]], [[291.3, 151.4], [280.3, 151.4]], [[310.6, 136.5], [301.9, 144.8]], [[310.6, 163.3], [301.9, 155.0]], [[259.9, 136.5], [270.6, 144.8]], [[259.9, 163.3], [270.6, 155.0]]];
    s.stroke(&bonds[0]);
    let path = s.pg.paths.last_mut().unwrap();
    path.pts = bonds.iter().flat_map(|b| [(true, b[0]), (false, b[1])]).collect();
    (path.x0, path.y0, path.x1, path.y1) = (259.9, 136.5, 310.6, 163.3);
    assert_eq!(drawn_structures(&s.pg).len(), 1);
}

#[test]
fn a_numbered_label_before_a_line_to_write_on_is_answer_space() {
    let mut s = asked(&["Describe two ways in which the cities are connected."]);
    for (i, t) in ["Way 1:", "Way 2:"].iter().enumerate() {
        let y = 130.0 + 40.0 * i as f32;
        let x = s.text(75.0, y, 11.0, t);
        s.stroke(&[[x + 3.0, y + 1.0], [540.0, y + 1.0]]);
    }
    let q = s.question(1);
    assert!(!q.contains("Way"), "{q}");
}

/// Edexcel Psychology Jun 2024 P2 Q4: bars on squared paper, the upright
/// scale left to fill in; its names and their title are still the chart's.
#[test]
fn names_under_bars_on_squared_paper_are_the_charts() {
    let mut s = asked(&["Complete the bar chart, with the scale for the y-axis.", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", ""]);
    for k in 0..=20 {
        s.stroke(&[[130.0, 110.0 + 10.0 * k as f32], [470.0, 110.0 + 10.0 * k as f32]]);
        s.stroke(&[[130.0 + 17.0 * k as f32, 110.0], [130.0 + 17.0 * k as f32, 310.0]]);
    }
    painted(&mut s, [240.0, 120.0, 268.0, 310.0], [30, 30, 30]);
    painted(&mut s, [410.0, 200.0, 438.0, 310.0], [30, 30, 30]);
    for (k, t) in ["Student A", "Student B", "Student C", "Student D"].iter().enumerate() {
        s.text(145.0 + 85.0 * k as f32, 326.0, 11.0, t);
    }
    s.text(275.0, 346.0, 11.0, "Participant");
    let lines = s.lines();
    assert!(!lines.iter().any(|l| l.contains("Student") || l.contains("Participant")), "{lines:?} {:?}", s.drawn());
}

/// AQA Spanish A-level Jun 2023 Q8: a text with boxes for the letters of the
/// words that fill it. A box to tick follows its answer.
#[test]
fn an_empty_box_in_a_sentence_is_a_gap_to_fill() {
    let mut s = asked(&["Completa el texto escogiendo la palabra.", ""]);
    let row = |s: &mut Sheet, y: f32, before: &str, after: &str| {
        let x = s.text(100.0, y, 11.0, before) + 5.0;
        s.frame(x, y - 18.0, x + 28.0, y + 10.0);
        if !after.is_empty() {
            s.text(x + 33.0, y, 11.0, after);
        }
    };
    row(&mut s, 130.0, "El cantante alzó su voz por los venezolanos a", "");
    row(&mut s, 158.0, "de las redes sociales. Envió un mensaje", "a todos sus seguidores que le");
    row(&mut s, 186.0, "echen una", "al pueblo de Venezuela.");
    row(&mut s, 214.0, "Ricky va a cantar por la", "de Venezuela y Cuba, y de sus hermanos");
    add_sentence_boxes(&mut s.pg);
    let q = s.question(1);
    let words: Vec<&str> = q.split_whitespace().collect();
    assert!(words.join(" ").contains(r"venezolanos a $\square$ de las redes sociales. Envió un mensaje $\square$ a todos sus seguidores que le echen una $\square$ al pueblo"), "{q}");
    assert!(words.join(" ").contains(r"cantar por la $\square$ de Venezuela"), "{q}");
    // Ruled as a word processor rules them (AQA French Jun 2022 Q5).
    let mut s = asked(&["Remplissez les cases avec la lettre.", ""]);
    let x = s.text(100.0, 130.0, 11.0, "Un jury choisira le") + 5.0;
    for bar in [[x, 112.0, x + 28.0, 112.5], [x, 140.0, x + 28.0, 140.5], [x, 112.5, x + 0.5, 140.0], [x + 27.5, 112.5, x + 28.0, 140.0]] {
        painted(&mut s, bar, [0, 0, 0]);
    }
    s.text(x + 33.0, 130.0, 11.0, "participant parmi des milliers de demandes.");
    add_sentence_boxes(&mut s.pg);
    assert!(s.question(1).split_whitespace().collect::<Vec<_>>().join(" ").contains(r"choisira le $\square$ participant"), "{}", s.question(1));
    // (A column of boxes to tick, beside statements of two lines: AQA English
    // Language Nov 2018 Q1.)
    let mut s = asked(&["Shade the boxes of the ones that you think are true.", ""]);
    for y in [120.0, 160.0, 200.0] {
        let end = s.text(100.0, y, 11.0, "Most cyclists are pleased about the number of dangerous");
        s.text(100.0, y + 13.0, 11.0, "incidents on the roads.");
        s.frame(end + 5.0, y - 10.0, end + 25.0, y + 5.0);
    }
    add_sentence_boxes(&mut s.pg);
    assert!(!s.question(1).contains("square"), "{}", s.question(1));
    let mut s = asked(&["¿Qué animal tiene el cantante? Marca una casilla.", ""]);
    row(&mut s, 130.0, "un gato muy pequeño", "un perro muy grande");
    add_sentence_boxes(&mut s.pg);
    assert!(!s.question(1).contains("square"), "{}", s.question(1));
}

/// Edexcel Design and Technology 2019 Q2; OCR B Physics Nov 2021 Q39.
#[test]
fn a_sample_line_in_a_sentence_is_shown() {
    let shown = |before: &str, after: &str| {
        let mut s = asked(&["Draw a net for the play cube.", ""]);
        let x = s.text(75.0, 120.0, 11.0, before) + 5.0;
        s.stroke(&[[x, 116.5], [x + 70.0, 116.5]]);
        s.text(x + 75.0, 120.0, 11.0, after);
        add_sample_lines(&mut s.pg);
        s.question(1)
    };
    let q = shown("Use a dashed line", "to show where the net would be folded.");
    assert!(q.contains("dashed line — — — to show"), "{q}");
    let q = shown("Complete the single flux loop", "started inside the rotor.");
    assert!(q.contains("flux loop ——— started inside"), "{q}");
    // (The bar of a fraction is none.)
    let mut s = asked(&["Sketch the graph.", ""]);
    let x = s.text(75.0, 120.0, 11.0, "Show that the energy of the orbit is") + 5.0;
    s.stroke(&[[x, 116.5], [x + 30.0, 116.5]]);
    s.text(x + 5.0, 113.0, 11.0, "ke");
    s.text(x + 8.0, 127.0, 11.0, "2r");
    s.text(x + 35.0, 120.0, 11.0, "and sketch it.");
    add_sample_lines(&mut s.pg);
    assert!(!s.question(1).contains('—'), "{}", s.question(1));
}

/// Sentences whose lines stand further apart, or in another column, than
/// lines of words do.
#[test]
fn a_sentence_goes_on_under_a_fraction_a_quote_and_a_speaker() {
    // A quotation's second line, under its first letter (Edexcel GCSE Jun
    // 2018 Q12).
    let mut s = asked(&["Alex says,", "", "", "(d) Is Alex correct?"]);
    s.text(98.0, 94.0, 11.0, "“In 2017, more tablets were sold than desktop computers. This means the shop makes");
    s.text(102.5, 108.0, 11.0, "more profit from the sale of tablets than from the sale of desktop computers.”");
    assert!(s.question(1).contains("the shop makes more profit"), "{}", s.question(1));
    // A play's speech beside who speaks (AQA Spanish Jun 2023 Q7).
    let mut s = asked(&["You read this extract from the play.", "", "", "", "", ""]);
    for (y, who, says) in [(110.0, "JUAN", "¿Para qué?"), (134.0, "YERMA", "Trabajas mucho, y no tienes tú el cuerpo lo bastante fuerte como"), (147.0, "", "para hacer el trabajo.")] {
        s.text(75.0, y, 11.0, who);
        s.text(160.0, y, 11.0, says);
    }
    assert!(s.question(1).contains("fuerte como para hacer el trabajo."), "{}", s.question(1));
    // An allocation for the quality of what is written (WJEC Physics Jun 2022
    // U3 Q3).
    let mut s = asked(&["Explain what is meant by the terms damping and resonance and discuss their", "importance in real systems giving an example for each."]);
    s.text(500.0, 94.0, 11.0, "[6 QER]");
    assert!(s.question(1).contains("discuss their importance"), "{}", s.question(1));
    // A sentence in justified print that opens with "A" (OCR B Physics Jun
    // 2018 Q12).
    let mut s = Sheet::new();
    s.faced(50.0, 80.0, 11.0, "Arial-BoldMT", false, true, "1");
    let mut x = 73.0;
    for w in "A converging lens produces a focused image at a distance of 0.40 m from the lens. The".split(' ') {
        x = s.text(x, 80.0, 11.0, w) + 6.6;
    }
    s.text(73.0, 93.0, 11.0, "magnification of the image is 2.0.");
    s.text(73.0, 119.0, 11.0, "What is the power of the lens?");
    assert!(s.question(1).contains("The magnification of the image"), "{}", s.question(1));
}

/// Edexcel A Biology Jun 2018 P1 Q8: the bars' names set up the page, and what
/// they name under them.
#[test]
fn a_title_under_names_set_up_the_page_is_the_charts() {
    let mut s = asked(&["*(d) The graph gives information about chloride transport.", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", ""]);
    s.stroke(&[[200.0, 110.0], [200.0, 210.0], [330.0, 210.0]]);
    for (k, v) in ["100", "75", "50", "25", "0"].iter().enumerate() {
        let y = 110.0 + 25.0 * k as f32;
        s.stroke(&[[195.0, y], [200.0, y]]);
        s.text(175.0, y + 4.0, 11.0, v);
    }
    for (k, (t, top)) in [("no mutation", 110.0), ("F508del", 206.0), ("G551D", 204.0), ("G551S", 202.0)].iter().enumerate() {
        let x = 205.0 + 30.0 * k as f32;
        painted(&mut s, [x, *top, x + 20.0, 210.0], [120, 120, 120]);
        let mut y = 280.0;
        for ch in t.chars() {
            let to = s.glyph(ch, x + 6.0, y, 11.0);
            let (advance, g) = (to - x - 6.0, s.last());
            (g.x0, g.x1, g.y0, g.y1, g.angle) = (x + 6.0, x + 14.0, y - advance, y, 90.0);
            y -= advance;
        }
    }
    s.text(225.0, 294.0, 11.0, "CFTR mutation");
    let lines = s.lines();
    assert!(!lines.iter().any(|l| l.contains("CFTR")), "{lines:?} {:?}", s.drawn());
}

/// AQA Maths Jun 2022 Q13: a statement as wide as the boxes beside it let it
/// be; WJEC Maths Jun 2022 C1H Q8: a picture beside the end of a sentence.
#[test]
fn a_sentence_goes_on_past_what_stands_beside_it() {
    let mut s = asked(&["Tick one box for each statement about the discs in the bag.", "", "", "", "", "", "", ""]);
    for (y, a, b) in [(130.0, "There are more green discs than", "blue discs."), (175.0, "In total there are 31 discs.", "")] {
        s.text(100.0, y, 11.0, a);
        s.text(100.0, y + 12.5, 11.0, b);
        for k in 0..3 {
            let x = 303.0 + 85.0 * k as f32;
            s.frame(x, y - 14.0, x + 34.0, y + 20.0);
        }
    }
    let q = s.question(1);
    assert!(q.contains("than blue discs."), "{q}");
    // The boxes ruled as a word processor rules them, a filled bar a side.
    let mut ruled = Sheet { pg: s.pg.clone() };
    ruled.pg.paths = s.pg.paths.iter().flat_map(|p| {
        let bar = |x0: f32, y0: f32, x1: f32, y1: f32| VPath { x0, y0, x1, y1, pts: vec![(true, [x0, y0]), (false, [x1, y0]), (false, [x1, y1]), (false, [x0, y1]), (false, [x0, y0])], filled: true, stroked: false };
        [bar(p.x0, p.y0, p.x1, p.y0 + 0.5), bar(p.x0, p.y1 - 0.5, p.x1, p.y1), bar(p.x0, p.y0 + 0.5, p.x0 + 0.5, p.y1 - 0.5), bar(p.x1 - 0.5, p.y0 + 0.5, p.x1, p.y1 - 0.5)]
    }).collect();
    let q = ruled.question(1);
    assert!(q.contains("than blue discs."), "{q}");
    let mut s = Sheet::new();
    s.faced(50.0, 80.0, 11.0, "Arial-BoldMT", false, true, "1");
    s.text(75.0, 80.0, 11.0, "Vikram wanted to find out how many moths there were in a small");
    s.text(75.0, 92.5, 11.0, "woodland.");
    s.text(75.0, 120.0, 11.0, "Show that his estimate of the number of moths was correct.");
    let pages = layout_document(vec![s.pg.clone()]);
    let map = build_layout_map(&pages);
    let q = question_body_with_figures(&pages, &map.questions[0], &[(0, [420.0, 74.0, 540.0, 150.0])]).text;
    assert!(q.contains("small woodland.") && q.find("woodland") < q.find("Show that"), "{q}");
}

// ── Drawings in pieces ──────────────────────────────────────────────────────

/// A ring of straight pieces.
fn ring(s: &mut Sheet, x: f32, y: f32, r: f32) {
    let pts: Vec<[f32; 2]> = (0..=24).map(|k| k as f32 * std::f32::consts::TAU / 24.0).map(|a| [x + r * a.cos(), y + r * a.sin()]).collect();
    s.stroke(&pts);
}

/// CIE Physics Jun 2024 P2 Q1: an arrow named "terminal velocity" beside a
/// sphere; OCR Fashion 2023 Q2: "Space for working:" over a Venn diagram.
#[test]
fn what_is_drawn_beside_a_drawing_goes_with_it() {
    let mut s = asked(&["Fig. 1.1 shows a sphere that falls through a liquid.", "", "", "", "", "", "", "", "", "", ""]);
    ring(&mut s, 330.0, 150.0, 30.0);
    s.arrow([180.0, 120.0], [180.0, 180.0]);
    s.text(195.0, 145.0, 11.0, "terminal");
    s.text(195.0, 158.0, 11.0, "velocity");
    assert!(holds(&s.drawn(), [179.0, 120.0, 360.0, 180.0]), "{:?}", s.drawn());
    let mut s = asked(&["Use the diagram to show the sets.", "", "", "", "", "", "", "", "", "", "", "", "", "", "", ""]);
    s.frame(90.0, 100.0, 500.0, 160.0);
    s.text(96.0, 114.0, 11.0, "Space for working:");
    ring(&mut s, 250.0, 230.0, 40.0);
    ring(&mut s, 300.0, 230.0, 40.0);
    assert!(holds(&s.drawn(), [210.0, 190.0, 340.0, 270.0]) && s.drawn().iter().all(|r| r[1] > 165.0), "{:?}", s.drawn());
}

/// Eduqas Maths Jun 2023 C1F Q2: a line from 0 to 1 to mark a chance on.
#[test]
fn a_line_numbered_at_its_ends_is_a_scale() {
    let scale = |ends: [&str; 2], ticks: usize| {
        let mut s = asked(&["Mark the chance of each on the line.", "", "", "", "", ""]);
        s.stroke(&[[120.0, 120.0], [420.0, 120.0]]);
        for k in 0..ticks {
            let x = 120.0 + 30.0 * k as f32;
            s.stroke(&[[x, 116.0], [x, 124.0]]);
        }
        s.text(117.0, 138.0, 11.0, ends[0]);
        s.text(417.0, 138.0, 11.0, ends[1]);
        holds(&s.drawn(), [120.0, 116.0, 420.0, 124.0])
    };
    assert!(scale(["0", "1"], 11));
    // (With words at its ends, and no marks along it, it is a line to write on.)
    assert!(!scale(["from", "to"], 0));
}

/// Edexcel Physics Jun 2018 Q14: two slits and a detector, nothing between
/// them; and a question that speaks of no drawing.
#[test]
fn pieces_with_their_names_are_a_drawing_where_the_text_speaks_of_one() {
    let slits = |line: &str| {
        let mut s = asked(&[line, "", "", "", "", "", "", "", "", "", ""]);
        for (y0, y1) in [(110.0, 145.0), (155.0, 170.0), (180.0, 215.0)] {
            s.frame(300.0, y0, 306.0, y1);
        }
        s.arrow([180.0, 162.0], [240.0, 162.0]);
        s.text(178.0, 178.0, 11.0, "beam of electrons");
        s.text(288.0, 228.0, 11.0, "barrier");
        s.drawn()
    };
    let drawn = slits("The apparatus used is shown.");
    assert!(holds(&drawn, [180.0, 110.0, 306.0, 215.0]), "{drawn:?}");
    let spare = slits("Explain what an electron is.");
    assert!(spare.is_empty(), "{spare:?}");
}

/// Edexcel IGCSE Physics Jun 2020 P2 Q7: four wires with their arrows, "A  B"
/// over two of them and "C  D" over the others.
#[test]
fn drawings_to_choose_from_are_one_picture_with_their_letters() {
    let mut s = asked(&["These diagrams show the force on a wire in a magnetic field.", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", ""]);
    for (x, y, l) in [(140.0, 120.0, "A"), (360.0, 120.0, "B"), (140.0, 230.0, "C"), (360.0, 230.0, "D")] {
        s.faced(x, y, 11.0, "Arial-BoldMT", false, true, l);
        ring(&mut s, x + 5.0, y + 20.0, 6.0);
        s.arrow([x + 5.0, y + 27.0], [x + 5.0, y + 60.0]);
        s.text(x + 14.0, y + 58.0, 11.0, "magnetic field");
    }
    let drawn = s.drawn();
    assert!(holds(&drawn, [140.0, 112.0, 371.0, 290.0]), "{drawn:?}");
    assert!(!s.lines().iter().any(|l| l.starts_with("A") || l.starts_with("C")), "{:?}", s.lines());
}

// ── Numbers, fractions and names set off their line ─────────────────────────

/// CIE German Jun 2024 P1 Q13: four scores in boxes, their letters under them.
#[test]
fn letters_under_a_row_of_options_open_them() {
    let mut s = asked(&["What was the score?", "", "", "", "", "", ""]);
    for (k, (t, l)) in [("23 - 19", "A"), ("13 - 9", "B"), ("21 - 18", "C"), ("30 - 23", "D")].into_iter().enumerate() {
        let x = 110.0 + 100.0 * k as f32;
        s.faced(x, 120.0, 18.0, "Arial-BoldMT", false, true, t);
        s.faced(x + 24.0, 160.0, 11.0, "Arial-BoldMT", false, true, l);
    }
    let lines = s.lines();
    assert!(lines.iter().any(|l| l.contains("A 23 - 19	B 13 - 9	C 21 - 18	D 30 - 23")), "{lines:?}");
}

/// AQA German Jun 2022 RF Q8: the part's number stands beside the middle of
/// its two lines.
#[test]
fn a_number_beside_the_middle_of_its_lines_opens_the_first() {
    let mut s = Sheet::new();
    s.text(100.0, 200.0, 11.0, "Teenagers feel frustrated if they do not understand social");
    s.faced(70.0, 206.5, 11.0, "Arial-BoldMT", false, true, "(c)");
    s.text(100.0, 213.0, 11.0, "media.");
    let lines = s.lines();
    assert!(lines.iter().any(|l| l.contains("(c) Teenagers feel") || l.contains("(c)** Teenagers feel")), "{lines:?}");
}

/// Edexcel FP2 Jun 2005 Q2: the fraction of "0 < x < π/2" a line height up.
#[test]
fn a_fraction_set_off_its_line_fills_the_hole_left_for_it() {
    let mut s = asked(&["Find the general solution for the values given.", "", "", "", ""]);
    let x = s.text(120.0, 118.0, 11.0, "0 < x < ");
    s.stroke(&[[x + 2.0, 107.0], [x + 14.0, 107.0]]);
    s.text(x + 5.0, 104.0, 11.0, "5");
    s.text(x + 5.0, 117.5, 11.0, "2");
    s.text(x + 18.0, 118.0, 11.0, ", x > 0");
    let q = s.question(1);
    assert!(q.contains(r"< \frac{5}{2}"), "{q}");
}

/// Edexcel Chemistry Jun 2025 P3 Q4: the ion over an arrow that is drawn.
#[test]
fn a_drawn_arrow_takes_the_name_over_it() {
    let mut s = asked(&["The equation for the reaction is shown.", "", "", "", "What is the catalyst?"]);
    let end = s.text(120.0, 116.0, 11.0, "ester + water");
    s.arrow([end + 8.0, 113.0], [end + 50.0, 113.0]);
    s.text(end + 66.0, 116.0, 11.0, "acid + alcohol");
    s.text(end + 18.0, 107.0, 11.0, "PPO");
    add_vector_arrows(&mut s.pg);
    let q = s.question(1);
    assert!(q.contains(r"\xrightarrow{\text{PPO}}"), "{q}");
}

/// Edexcel Psychology Jun 2024 P2 Q20: a starred number hard by its text.
#[test]
fn a_starred_number_does_not_hold_its_first_line_back() {
    let mut s = Sheet::new();
    s.text(43.0, 80.0, 12.0, "*1");
    s.text(57.5, 80.0, 12.0, "The class has a mock examination in two weeks. He has done no revision for");
    s.text(57.5, 94.0, 12.0, "this and believes it is too late for any revision to make a difference to him.");
    s.text(500.0, 120.0, 12.0, "[9]");
    let lines = s.lines();
    let pages = layout_document(vec![s.pg.clone()]);
    let flows = crate::flow::flowing_lines(&s.pg, &pages[0].lines, &Default::default());
    assert!(!flows.is_empty(), "{lines:?}");
}

/// OCR PE 2023 P1 Q4: "the structure labelled / A."; and a drawing's note.
#[test]
fn a_bold_letter_that_ends_a_sentence_goes_on_its_line() {
    let mut s = asked(&["Describe the direction of movement of oxygen that takes place at the structure labelled"]);
    s.faced(75.0, 94.0, 11.0, "Arial-BoldMT", false, true, "A");
    s.text(83.5, 94.0, 11.0, ".");
    let q = s.question(1);
    assert!(q.contains("structure labelled A.") || q.contains("structure labelled **A**."), "{q}");
}

// ── What belongs to a question, a picture or neither ────────────────────────

const BOLD: &str = "Arial-BoldMT";

/// CIE German Jun 2024 P1: "Fragen 1–8", its instruction and who speaks, over
/// the paper's first question; Eduqas Computer Science Jun 2018 C2: the page of
/// its scenario, under an underlined heading.
#[test]
fn what_is_printed_for_the_first_questions_is_on_their_cards() {
    let cover = || {
        let mut s = Sheet::new();
        s.text(50.0, 120.0, 11.0, "There are two questions on this paper.");
        s.pg
    };
    let questions = |s: &mut Sheet, y: f32, asks: [&str; 2]| {
        for (n, t) in asks.into_iter().enumerate() {
            let y = y + 100.0 * n as f32;
            s.faced(50.0, y, 11.0, BOLD, false, true, &(n + 1).to_string());
            s.text(75.0, y, 11.0, t);
            s.text(520.0, y + 40.0, 11.0, "[1]");
        }
    };
    let cards = |sheets: Vec<PageGlyphs>| -> Vec<String> {
        let pages = layout_document(sheets);
        build_layout_map(&pages).questions.iter().map(|q| question_body(&pages, q).text).collect()
    };
    let mut s = Sheet::new();
    s.faced(260.0, 72.0, 11.0, BOLD, false, true, "Fragen 1–2");
    s.text(50.0, 98.0, 11.0, "Sie hören jetzt einige Bemerkungen oder Gespräche.");
    s.text(50.0, 124.0, 11.0, "Phillip telefoniert mit Melanie.");
    questions(&mut s, 160.0, ["In welchem Fach hat Phillip Hausaufgaben?", "Mit wem verbringt Melanie Samstag?"]);
    let texts = cards(vec![cover(), s.pg]);
    assert!(texts.len() == 2 && texts.iter().all(|t| t.contains("Fragen 1–2") && t.contains("Phillip telefoniert mit Melanie.")), "{texts:#?}");

    let mut story = Sheet::new();
    let end = story.text(50.0, 100.0, 11.0, "Scenario");
    story.stroke(&[[50.0, 101.5], [end, 101.5]]);
    story.text(50.0, 140.0, 11.0, "StarLight Coffee is a small independent retailer that sells coffee to take away.");
    let mut s = Sheet::new();
    questions(&mut s, 80.0, ["State one class the system in the scenario will need.", "State one use of the scenario’s loyalty points."]);
    let texts = cards(vec![cover(), story.pg, s.pg]);
    assert!(texts.len() == 2 && texts.iter().all(|t| t.contains("small independent retailer")), "{texts:#?}");
}

/// CIE French Jun 2024 P2 Q5: each person's picture beside their name and what
/// they say, all in one box.
#[test]
fn a_name_over_what_somebody_says_is_no_label_of_their_picture() {
    let mut s = asked(&["Quelle option convient le mieux à cette personne ?", "", "", "", "", "", "", "", ""]);
    s.pg.images.push([96.0, 110.0, 181.0, 195.0]);
    s.frame(96.0, 110.0, 468.0, 195.0);
    s.faced(187.0, 124.0, 11.0, BOLD, false, true, "Florence");
    for (k, t) in ["Je n’ai pas beaucoup d’argent mais je voudrais passer", "cinq jours à la montagne avec trois amis. On a l’intention", "de préparer les repas à tour de rôle."].iter().enumerate() {
        s.text(187.0, 137.0 + 13.0 * k as f32, 11.0, t);
    }
    let pages = layout_document(vec![s.pg]);
    let crop = figure_crop_rect(&pages[0], pages[0].figures[0]);
    let map = build_layout_map(&pages);
    let q = question_body_with_figures(&pages, &map.questions[0], &[(0, crop)]).text;
    assert!(q.contains("Florence") && q.contains("On a l’intention de préparer les repas à tour de rôle."), "{crop:?} {q}");
}

/// Eduqas Economics Jun 2022 C2 Figure 2: names at the ends of a chart's
/// arrows, in two lines each, the first of them long.
#[test]
fn a_long_label_over_a_short_one_stays_in_its_picture() {
    let mut s = asked(&["The figure shows some forecasts of the price of a house.", "", "", "", "", "", "", "", ""]);
    s.pg.images.push([96.0, 110.0, 250.0, 200.0]);
    s.text(254.0, 140.0, 8.0, "Savills (estate agent) assuming Brexit deal");
    s.text(254.0, 150.0, 8.0, "+8% over three years");
    let pages = layout_document(vec![s.pg]);
    let map = build_layout_map(&pages);
    let q = question_body_with_figures(&pages, &map.questions[0], &[(0, [91.0, 105.0, 470.0, 205.0])]).text;
    assert!(q.contains("some forecasts") && !q.contains("Savills") && !q.contains("three years"), "{q}");
}

/// Edexcel German 2020 P1 Q6: a passage in a round-cornered box, then "Kreuzen
/// Sie ⊠ die vier richtigen Sätze an" and a box like it before each statement.
#[test]
fn crossed_boxes_in_the_text_are_no_drawing() {
    let mut s = asked(&["Lesen Sie diesen Ausschnitt.", "", "", "", "", "", "", "", "", "", "", ""]);
    s.stroke(&[[78.0, 100.0], [492.0, 100.0], [500.0, 108.0], [500.0, 142.0], [492.0, 150.0], [78.0, 150.0], [70.0, 142.0], [70.0, 108.0], [78.0, 100.0]]);
    s.text(80.0, 118.0, 11.0, "Es vergingen eineinhalb Monate bis zu meiner Anhörung über meinen");
    s.text(80.0, 132.0, 11.0, "Aufenthaltsstatus. Er sollte meine Geschichte direkt hören.");
    s.text(75.0, 176.0, 11.0, "Kreuzen Sie die vier richtigen Sätze an.");
    for (x, y) in [(255.0, 167.0), (75.0, 190.0), (75.0, 206.0), (75.0, 222.0)] {
        s.frame(x, y, x + 9.0, y + 9.0);
        s.stroke(&[[x + 1.0, y + 1.0], [x + 8.0, y + 8.0]]);
        s.stroke(&[[x + 8.0, y + 1.0], [x + 1.0, y + 8.0]]);
    }
    let drawn = s.drawn();
    assert!(drawn.iter().all(|r| r[3] < 165.0), "{drawn:?}");
    assert!(s.question(1).contains("Es vergingen eineinhalb Monate"), "{}", s.question(1));
}

/// Edexcel Spanish Jun 2023 P1 Q1: the box stands in the sentence.
#[test]
fn a_crossed_box_between_words_is_a_sign_of_the_sentence() {
    let mut s = asked(&["Escucha este reportaje sobre un festival.", "", ""]);
    let x = s.text(75.0, 120.0, 11.0, "Pon una equis") + 3.0;
    s.frame(x, 111.5, x + 9.0, 120.5);
    s.stroke(&[[x + 1.0, 112.5], [x + 8.0, 119.5]]);
    s.stroke(&[[x + 8.0, 112.5], [x + 1.0, 119.5]]);
    s.text(x + 12.0, 120.0, 11.0, "en la casilla apropiada.");
    add_crossed_boxes(&mut s.pg);
    let q = s.question(1);
    assert!(q.contains("Pon una equis ☒ en la casilla apropiada."), "{q}");
}

/// OCR A Science Jun 2024 P5 Q10: "Oldest ⟶ Newest", too long an arrow for a
/// reaction's.
#[test]
fn an_arrow_from_word_to_word_is_an_arrow() {
    let mut s = asked(&["What is the order of each scientist’s contribution?", ""]);
    let x = s.text(75.0, 120.0, 11.0, "Oldest") + 5.0;
    s.arrow([x, 116.5], [x + 90.0, 116.5]);
    s.text(x + 96.0, 120.0, 11.0, "Newest");
    add_vector_arrows(&mut s.pg);
    add_sample_lines(&mut s.pg);
    let q = s.question(1);
    assert!(q.contains(r"Oldest $\rightarrow$ Newest"), "{q}");
}

/// Edexcel Geography Jun 2022 P1's booklet ends with whose pictures it prints;
/// OCR A Physics Jun 2018 P3 sets its footer level with the last answer line.
#[test]
fn whose_paper_and_pictures_these_are_is_no_question() {
    let mut s = asked(&["Suggest one factor that could increase the risk.", ""]);
    s.faced(50.0, 300.0, 11.0, BOLD, false, true, "Acknowledgments");
    s.text(50.0, 320.0, 9.0, "Pearson Education Ltd. gratefully acknowledges all following sources used in the preparation of this paper:");
    s.text(50.0, 332.0, 9.0, "Figure 1a: © Best View Stock/Getty Images");
    let lines = s.lines();
    assert!(!lines.iter().any(|l| l.contains("Acknowledgments") || l.contains("Getty")), "{lines:?}");
    // (A passage may speak of them.)
    let mut s = asked(&["Suggest one factor that could increase the risk.", ""]);
    s.faced(50.0, 300.0, 11.0, BOLD, false, true, "Acknowledgements");
    s.text(50.0, 320.0, 11.0, "The writer thanks her mother.");
    assert!(s.lines().iter().any(|l| l.contains("her mother")), "{:?}", s.lines());

    let mut s = asked(&["Explain why."]);
    s.text(61.0, 785.0, 6.0, "© OCR 2018");
    s.text(96.0, 778.8, 11.0, &format!("{} [2]", ".".repeat(130)));
    let lines = s.lines();
    assert!(!lines.iter().any(|l| l.contains("OCR")), "{lines:?}");
}

/// Eduqas Economics Jun 2022 C2 Figure 6: only the first and the last year are
/// named, and the curve stays clear of the axis they stand under.
#[test]
fn the_names_of_an_axis_ends_are_the_charts() {
    let mut s = asked(&["The figure shows how many homes were built.", "", "", "", "", "", "", "", "", "", "", "", "", "", "", ""]);
    s.stroke(&[[170.0, 110.0], [170.0, 250.0]]);
    s.stroke(&[[170.0, 250.0], [295.0, 250.0]]);
    for (k, v) in ["400", "300", "200", "100", "0"].iter().enumerate() {
        let y = 110.0 + 35.0 * k as f32;
        s.stroke(&[[166.0, y], [170.0, y]]);
        s.text(144.0, y + 4.0, 11.0, v);
    }
    s.stroke(&[[173.0, 175.0], [205.0, 200.0], [240.0, 205.0], [292.0, 170.0]]);
    s.text(150.0, 270.0, 11.0, "2006–07");
    s.text(275.0, 270.0, 11.0, "2017–18");
    let lines = s.lines();
    assert!(!lines.iter().any(|l| l.contains("2006")), "{lines:?} {:?}", s.drawn());
}

// ── Signs and fonts that say less than they show ────────────────────────────

/// Edexcel C4 Jan 2011 Q7: a root sign drawn as its outline, before a bracket.
#[test]
fn a_root_sign_drawn_as_an_outline_is_read() {
    let mut s = asked(&["Complete the table for the values of the function that is given below here.", ""]);
    let x = s.text(100.0, 120.0, 12.0, "y = 4 + ") + 1.0;
    let turns = [(484, 917), (520, 917), (367, -38), (125, 462), (27, 417), (10, 449), (159, 522), (356, 120), (484, 917)];
    let pts: Vec<(bool, [f32; 2])> = turns.iter().enumerate().map(|(i, &(a, b))| (i == 0, [x + a as f32 * 0.012, 120.0 - b as f32 * 0.012])).collect();
    s.pg.paths.push(VPath { x0: x + 0.12, y0: 109.0, x1: x + 6.24, y1: 120.46, pts, filled: true, stroked: false });
    s.text(x + 6.6, 120.0, 12.0, "(x + 1)");
    add_outline_glyphs(&mut s.pg);
    assert!(s.pg.paths.is_empty(), "the outline is the sign");
    let q = s.question(1);
    assert!(q.contains(r"\sqrt{(\mathrm{x} + 1)}"), "{q}");
}

/// Edexcel IGCSE Physics Jun 2020 P2 Q5: a car and an aeroplane out of a font
/// of signs, over their names.
#[test]
fn a_large_sign_of_a_font_of_signs_is_a_picture() {
    let sign = |size: f32| {
        let mut s = asked(&["The chart shows how a country uses its energy.", "", "", "", "", ""]);
        s.glyph(UNKNOWN_GLYPH, 200.0, 140.0, size);
        s.last().raw = 0xF051;
        s.last().x1 = 200.0 + 0.8 * size;
        take_picture_signs(&mut s.pg);
        (s.pg.images.len(), s.pg.glyphs.iter().filter(|g| g.ch == UNKNOWN_GLYPH).count())
    };
    assert_eq!(sign(40.0), (1, 0));
    // (One as small as a letter is a sign that could not be read.)
    assert_eq!(sign(14.0), (0, 1));
}

/// CIE from 2025: a bar code in letters at the top of the page, and its number.
#[test]
fn a_bar_code_set_as_letters_is_no_text() {
    let mut s = asked(&["State what is meant by the term mass."]);
    let from = s.pg.glyphs.len();
    s.text(180.0, 40.0, 11.0, "abcdefghijklmnop");
    for g in &mut s.pg.glyphs[from..] {
        g.ch = UNKNOWN_GLYPH;
    }
    s.text(200.0, 60.0, 11.0, "*0000800000002*");
    let page = &layout_document(vec![s.pg.clone()])[0];
    assert!(page.lines.iter().all(|l| !l.text.contains(UNKNOWN_GLYPH) && !l.text.contains("00008")), "{:?}", s.lines());
}

/// CIE Further Maths Jun 2025: a page in the font a program made of all its
/// fonts reads "r > 0" as "r 2 0". The page is shown, not read.
#[test]
fn a_page_whose_font_names_its_signs_wrongly_is_shown() {
    let page = |font: &str| {
        let mut s = Sheet::new();
        s.faced(50.0, 80.0, 11.0, font, false, true, "1");
        s.faced(75.0, 80.0, 11.0, font, false, false, "Find the values of r for which r 2 0 and show that the sum is even.");
        s.faced(520.0, 110.0, 11.0, font, false, false, "[4]");
        layout_document(vec![s.pg]).remove(0)
    };
    let joined = page("AllAndNoneMT");
    assert!(!joined.lines.iter().any(|l| l.text.contains("r 2 0")) && holds(&joined.figures, [75.0, 73.0, 400.0, 80.0]), "{:?} {:?}", joined.lines.iter().map(|l| &l.text).collect::<Vec<_>>(), joined.figures);
    assert!(page(TEXT).lines.iter().any(|l| l.text.contains("r 2 0")));
    // A few words of it on a page of another font are not to be trusted.
    let mut s = asked(&["Find the values of the constant for which the sum of the terms is even."]);
    s.faced(75.0, 120.0, 11.0, "AllAndNoneMT", false, false, "r B 20");
    doubt_joined_font(&mut s.pg);
    let read: String = s.pg.glyphs.iter().filter(|g| joined_font(g)).map(|g| g.ch).collect();
    assert_eq!(read, format!("{UNKNOWN_GLYPH}B20"));
}

/// Eduqas English Language Oct 2020 AS: "4−9" printed with a true minus is a
/// sum; with a dash it is a range.
#[test]
fn a_printed_minus_is_no_range() {
    let page = |sign: char| asked(&[&format!("Write down the value of the expression 4{sign}9 when it is worked out in full.")]).question(1);
    assert!(page('−').contains("$4-9$"), "{}", page('−'));
    assert!(page('–').contains("4–9"), "{}", page('–'));
}

// ── Charts, their keys and the names of their axes ──────────────────────────

/// Edexcel IGCSE Economics Jan 2023 P1 Q2: a pie chart, and down its side the
/// firms, each after a square of its own shade.
#[test]
fn a_key_in_a_column_beside_a_chart_is_the_charts() {
    let mut s = asked(&["The chart shows the market share of five firms.", "", "", "", "", "", "", "", "", "", "", "", ""]);
    ring(&mut s, 200.0, 170.0, 60.0);
    for (k, end) in [[200.0, 110.0], [257.0, 151.0], [165.0, 219.0], [143.0, 151.0]].into_iter().enumerate() {
        s.stroke(&[[200.0, 170.0], end]);
        s.text(170.0 + 30.0 * (k % 2) as f32, 150.0 + 40.0 * (k / 2) as f32, 9.0, ["24%", "23%", "22%", "31%"][k]);
    }
    for k in 0..4 {
        let y = 130.0 + 22.0 * k as f32;
        painted(&mut s, [330.0, y, 340.0, y + 10.0], [40 + 50 * k as u8; 3]);
        s.text(345.0, y + 9.0, 12.0, &format!("Firm {}", k + 1));
    }
    let lines = s.lines();
    assert!(!lines.iter().any(|l| l.contains("Firm")) && holds(&s.drawn(), [140.0, 110.0, 375.0, 206.0]), "{lines:?} {:?}", s.drawn());
}

/// CIE Biology Jun 2021 P5 Fig. 1.2: a sketch of a curve, its two axes one
/// stroke with nothing along them but the title.
#[test]
fn the_title_of_an_axis_without_values_is_the_charts() {
    let sketch = |title: &str| {
        let mut s = asked(&["Fig. 1.2 shows the results.", "", "", "", "", "", "", "", "", "", "", "", "", ""]);
        s.stroke(&[[180.0, 110.0], [180.0, 230.0], [380.0, 230.0]]);
        s.stroke(&[[180.0, 230.0], [220.0, 180.0], [280.0, 145.0], [370.0, 135.0]]);
        s.text(200.0, 244.0, 11.0, title);
        s.lines()
    };
    let lines = sketch("percentage concentration of ONPG");
    assert!(!lines.iter().any(|l| l.contains("ONPG")), "{lines:?}");
    let lines = sketch("The curve levels off at the end.");
    assert!(lines.iter().any(|l| l.contains("levels off")), "{lines:?}");
}

/// Edexcel A Economics Jun 2023 P2 Q2: bars with their values over them, on a
/// frame a table could have.
#[test]
fn bars_on_one_foot_are_a_chart() {
    let mut s = asked(&["The chart shows the rate of unemployment.", ""]);
    let frame = [150.0, 110.0, 400.0, 230.0];
    let bars = |s: &mut Sheet, tops: [f32; 5]| {
        for (k, top) in tops.into_iter().enumerate() {
            painted(s, [170.0 + 45.0 * k as f32, top, 190.0 + 45.0 * k as f32, 230.0], [90, 90, 90]);
        }
    };
    bars(&mut s, [140.0, 150.0, 135.0, 170.0, 160.0]);
    assert!(holds_bars(&s.pg, frame));
    // (Cells shaded to one height are a table's.)
    let mut s = asked(&["Complete the table.", ""]);
    bars(&mut s, [140.0; 5]);
    assert!(!holds_bars(&s.pg, frame));
}

// ── Letters and names of drawings ───────────────────────────────────────────

/// AQA Physics Jun 2020 P2 Q16: "A   B" stands well above its drawings, too far
/// to be printed with each. Under its drawings a letter goes with its own.
#[test]
fn letters_far_over_their_drawings_make_them_one_picture() {
    let set = |letters: f32| {
        let mut s = asked(&["Which diagram shows the lines near a point charge?", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", ""]);
        for (y, pair) in [(170.0, ["A", "B"]), (330.0, ["C", "D"])] {
            for (x, l) in [140.0, 340.0].into_iter().zip(pair) {
                s.faced(x + 45.0, y + letters, 11.0, BOLD, false, true, l);
                ring(&mut s, x + 50.0, y + 35.0, 35.0);
                ring(&mut s, x + 50.0, y + 35.0, 20.0);
            }
        }
        s.drawn()
    };
    let far = set(-52.0);
    assert!(holds(&far, [155.0, 111.0, 425.0, 400.0]), "{far:?}");
    let under = set(88.0);
    assert!(under.len() == 4 && holds(&under, [155.0, 170.0, 225.0, 257.0]), "{under:?}");
}

/// OCR A Chemistry Jun 2024 P2 Q21: under each drawing a name of two lines.
#[test]
fn a_name_of_two_lines_under_a_drawing_goes_with_it_whole() {
    let mut s = asked(&["The diagram shows the experiment.", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "Explain why."]);
    two_drawings(&mut s);
    let foot = s.drawn().iter().map(|r| r[3]).fold(0.0, f32::max);
    let xs: Vec<f32> = s.drawn().iter().map(|r| 0.5 * (r[0] + r[2])).collect();
    for (x, name) in xs.iter().zip([["Solution of salt", "in dilute acid"], ["Add silver", "nitrate solution"]]) {
        for (k, t) in name.iter().enumerate() {
            let w: f32 = t.chars().map(|c| Sheet::width(c, 11.0)).sum();
            s.text(x - 0.5 * w, foot + 16.0 + 13.0 * k as f32, 11.0, t);
        }
    }
    let lines = s.lines();
    assert!(!lines.iter().any(|l| l.contains("dilute") || l.contains("nitrate") || l.contains("silver")), "{lines:?} {:?}", s.drawn());
}

/// CIE Biology Jun 2021 P5 Q1: a reaction in words round a drawn arrow, with
/// its caption under it.
#[test]
fn a_reaction_over_its_caption_is_one_picture() {
    let mut s = asked(&["The enzyme breaks the compound down, as shown in Fig. 1.1.", "", "", "", "", "", "State what is meant by the term enzyme."]);
    let x = s.text(130.0, 116.0, 11.0, "ONPG");
    s.arrow([x + 10.0, 112.0], [x + 110.0, 112.0]);
    s.text(x + 25.0, 107.0, 11.0, "galactosidase");
    s.text(x + 122.0, 116.0, 11.0, "ONP  +  galactose");
    s.faced(280.0, 140.0, 11.0, BOLD, false, true, "Fig. 1.1");
    let drawn = s.drawn();
    assert!(holds(&drawn, [130.0, 100.0, x + 160.0, 116.0]), "{drawn:?}");
    assert!(!s.lines().iter().any(|l| l.contains("ONPG")) && s.lines().iter().any(|l| l.contains("Fig. 1.1")), "{:?}", s.lines());
}

/// WJEC English Literature: "1 2" in its two boxes, half a line under the
/// first line it numbers.
#[test]
fn a_number_a_little_under_its_first_line_opens_it() {
    let mut s = Sheet::new();
    s.text(100.0, 80.0, 11.0, "Romeo and Juliet is a play about conflict. Write about how this is shown.");
    s.faced(50.0, 84.5, 11.0, BOLD, false, true, "1");
    s.faced(64.0, 84.5, 11.0, BOLD, false, true, "2");
    s.text(520.0, 110.0, 11.0, "[20]");
    let lines = s.lines();
    assert!(lines[0].starts_with("1 2 Romeo and Juliet") || lines[0].starts_with("12 Romeo and Juliet"), "{lines:?}");
}

/// Biology WJEC England AS Oct 2020 Q5: "Identify the stages shown by:", then
/// "P ……", "Q ……", the last with the marks.
#[test]
fn letters_asked_about_are_kept_with_the_marks_after_the_last() {
    let mut s = asked(&["Identify the stages of the cell cycle shown by:"]);
    s.pg.glyphs.truncate(s.pg.glyphs.len() - 3);
    for (k, l) in ["P", "Q", "R"].iter().enumerate() {
        let dots = ".".repeat(100);
        s.text(90.0, 104.0 + 20.0 * k as f32, 11.0, &format!("{l} {dots}{}", if k == 2 { " [3]" } else { "" }));
    }
    let q = s.question(1);
    assert!(["P", "Q", "R"].iter().all(|l| q.lines().any(|t| t.trim_start().starts_with(l) && t.trim().len() < 12 || t.trim() == *l)), "{q}");
}

/// CIE Spanish and French AS: "PLAN:" over the lines to plan on is of the
/// answer; a heading "Report:" over its own text is not.
#[test]
fn what_is_to_be_written_is_no_text_of_the_question() {
    let mut s = asked(&["Write between 100 and 150 words about it.", "", ""]);
    s.text(75.0, 130.0, 11.0, "PLAN:");
    s.text(75.0, 260.0, 11.0, &".".repeat(140));
    assert!(!s.lines().iter().any(|l| l.contains("PLAN")), "{:?}", s.lines());
    let mut s = asked(&["Read what the engineers wrote about it.", "", ""]);
    s.text(75.0, 130.0, 11.0, "REPORT:");
    s.text(75.0, 146.0, 11.0, "The bridge was closed for a month while its cables were being replaced by a crew.");
    assert!(s.lines().iter().any(|l| l.contains("REPORT")), "{:?}", s.lines());
}

/// WJEC English Literature: "Answer 1 1 and either 1 2 or 1 3", with the
/// extract that 1 1 asks about on the page after all three.
#[test]
fn a_page_on_the_opposite_side_is_of_the_question_that_sends_to_it() {
    let mut first = Sheet::new();
    for (n, t) in ["Read the extract on the opposite page. How does the writer show fear?", "Write about how fear matters in the play.", "Write about how a leader is shown in the play."].iter().enumerate() {
        let y = 80.0 + 60.0 * n as f32;
        first.faced(50.0, y, 11.0, BOLD, false, true, &(n + 1).to_string());
        first.text(75.0, y, 11.0, t);
        first.text(520.0, y + 20.0, 11.0, "[20]");
    }
    let mut second = Sheet::new();
    for k in 0..6 {
        second.text(75.0, 80.0 + 14.0 * k as f32, 11.0, "The door opened slowly and the light went out across the hall.");
    }
    let pages = layout_document(vec![first.pg, second.pg]);
    let map = build_layout_map(&pages);
    let has: Vec<bool> = map.questions.iter().map(|q| question_body(&pages, q).text.contains("The door opened slowly")).collect();
    assert_eq!(has, [true, false, false]);
}

/// WJEC English Literature Jun 2022: the page is the end of the question that
/// sends to it. Its first part asks about the extract and its second does not.
#[test]
fn an_extract_on_the_opposite_page_stands_with_the_part_that_asks_about_it() {
    let mut first = Sheet::new();
    first.faced(50.0, 80.0, 11.0, BOLD, false, true, "1");
    for (y, t) in [(80.0, "(a) Read the extract on the opposite page. Then answer the following question:"), (100.0, "How does the writer show fear here?"), (160.0, "(b) Write about how a leader is shown in the whole play.")] {
        first.text(75.0, y, 11.0, t);
    }
    first.text(520.0, 120.0, 11.0, "[10]");
    first.text(520.0, 180.0, 11.0, "[20]");
    let mut second = Sheet::new();
    for k in 0..6 {
        second.text(75.0, 80.0 + 14.0 * k as f32, 11.0, "The door opened slowly and the light went out across the hall.");
    }
    let pages = layout_document(vec![first.pg, second.pg]);
    let map = build_layout_map(&pages);
    let q = question_body(&pages, &map.questions[0]).text;
    let at = |t: &str| q.find(t).unwrap_or_else(|| panic!("{t}: {q}"));
    assert!(at("answer the following question:") < at("The door opened") && at("The door opened") < at("How does the writer") && at("How does the writer") < at("(b)"), "{q}");
}

/// WJEC History: "look at Figure 3 and read Extract B, then answer Question
/// 7." and two parts; the extract is printed after them, and read before.
#[test]
fn a_source_the_question_sends_to_first_is_read_first() {
    let mut s = Sheet::new();
    s.faced(50.0, 80.0, 11.0, BOLD, false, true, "1");
    s.text(75.0, 80.0, 11.0, "Look at Figure 3 and read Extract B, then answer the question.");
    s.text(75.0, 110.0, 11.0, "(a) Give one reason for the change.");
    s.text(520.0, 130.0, 11.0, "[4]");
    s.text(75.0, 150.0, 11.0, "(b) Explain what followed from it.");
    s.text(520.0, 170.0, 11.0, "[8]");
    s.faced(75.0, 220.0, 11.0, BOLD, false, true, "Extract B");
    s.text(75.0, 240.0, 11.0, "The mills closed one after another.");
    let pages = layout_document(vec![s.pg]);
    let mut q = build_layout_map(&pages).questions.remove(0);
    let from = q.lines.iter().position(|&(p, l)| pages[p].lines[l].text.contains("Extract B") && !pages[p].lines[l].text.contains("Look")).unwrap();
    assert_eq!(sources_first(&pages, &q), None, "nothing is appended to it");
    q.reference_from = Some(from);
    q.attached.push(crate::layout::AheadWindow { start_page: 0, start_y: 200.0, end_page: 0, end_y: 300.0, appended: true, whole: None, asked: None });
    assert_eq!(sources_first(&pages, &q), Some(1));
}

/// The same with parts that have the question's number before their own, each
/// in a box ("1 1", "1 2", WJEC English Literature).
#[test]
fn a_source_is_read_before_parts_numbered_in_boxes() {
    let mut s = Sheet::new();
    s.text(50.0, 80.0, 11.0, "Look at Figure 3 and read Extract B, then answer the question.");
    s.text(50.0, 110.0, 11.0, "1  1  Give one reason for the change.");
    s.text(50.0, 150.0, 11.0, "1  2  Explain what followed from it.");
    s.text(50.0, 240.0, 11.0, "The mills closed one after another.");
    let pages = layout_document(vec![s.pg]);
    let n = pages[0].lines.len();
    assert_eq!(n, 4, "{:?}", pages[0].lines.iter().map(|l| &l.text).collect::<Vec<_>>());
    let source = crate::layout::AheadWindow { start_page: 0, start_y: 200.0, end_page: 0, end_y: 300.0, appended: true, whole: None, asked: None };
    let q = |number: u32| {
        let mut q = build_layout_map(&layout_document(vec![asked(&["Name it."]).pg])).questions.remove(0);
        (q.number, q.lines, q.reference_from, q.attached) = (number, (0..n).map(|l| (0, l)).collect(), Some(3), vec![source]);
        q
    };
    assert_eq!(sources_first(&pages, &q(1)), Some(1));
    // (A row of numbers that is not this question's.)
    assert_eq!(sources_first(&pages, &q(2)), None);
}

/// AQA prints "0 1 . 2" for a part; an amount at the head of a line is no label.
#[test]
fn a_parts_printed_number_is_no_amount() {
    let labels = |lines: &[&str]| {
        let pages = layout_document(vec![asked(lines).pg]);
        let mut q = build_layout_map(&pages).questions.remove(0);
        q.number = 1;
        crate::finish::printed_labels(&pages, &q).into_iter().map(|l| l.1).collect::<Vec<_>>()
    };
    assert_eq!(labels(&["The table shows the number of visitors to the park.", "0 1 . 1 Name the year that had the most.", "0 1 . 2 Give a reason for this."]), ["01.1", "01.2"]);
    assert_eq!(labels(&["(a) In that year the number of visitors to the park was more than", "1.1 million people. Give a reason for this."]), Vec::<String>::new());
}

/// AQA Geography Jun 2019 P2: "Scale" beside the table of Figure 9.
#[test]
fn a_picture_leaves_out_the_border_of_the_table_beside_it() {
    let lp = LayoutPage { width: 595.0, height: 842.0, tables: vec![[202.0, 90.0, 400.0, 310.0]], ..Default::default() };
    let c = with_margin(&lp, [100.0, 100.0, 199.0, 300.0]);
    assert!(c[2] < 202.0 && c[2] >= 199.0, "{c:?}");
    assert_eq!([c[0], c[1], c[3]], [95.0, 95.0, 305.0]);
}

/// OCR Physics: "a frequency range 10 Hz–20 kHz".
#[test]
fn a_range_with_its_unit_twice_is_no_difference() {
    assert_eq!(hyphens_as_text(r"A person can hear a frequency range $10 \text{Hz}-20$ kHz in a quiet room", &[]).as_deref(), Some("A person can hear a frequency range 10 Hz–20 kHz in a quiet room"));
    // (Printed with a minus sign, it is one.)
    assert_eq!(hyphens_as_text(r"What is the value of $10 \text{Hz}-20$ kHz in this case", &["10Hz−20"]), None);
}

/// A heading in bold at the head of a page opens a paragraph, short as it is.
#[test]
fn a_heading_at_the_head_of_a_page_stands_apart() {
    let opens = |bold: bool, end: &str| {
        let mut first = asked(&["The survey was made in May by a group of ten students.", &format!("They wrote down all that they saw{end}")]);
        first.pg.glyphs.retain(|g| g.oy < 100.0);
        let mut second = Sheet::new();
        second.faced(75.0, 80.0, 11.0, if bold { BOLD } else { TEXT }, false, bold, "The results");
        second.text(75.0, 94.0, 11.0, "More birds were seen in the wood than in the fields around it.");
        let pages = layout_document(vec![first.pg, second.pg]);
        opens_page((&pages[0], pages[0].lines.len() - 1), (&pages[1], 0))
    };
    assert!(opens(true, "."));
    assert!(!opens(false, "."), "two plain words may end the sentence");
    assert!(!opens(true, " on"), "a sentence that goes on");
}

/// Edexcel Chemistry Jun 2025 P3 Q4: what is written over an arrow may hold a
/// sign that means something in maths.
#[test]
fn a_label_over_an_arrow_keeps_its_own_signs() {
    let mut s = asked(&["The equation for the reaction is shown.", "", "", "", "What is the yield?"]);
    let end = s.text(120.0, 116.0, 11.0, "ester + water");
    s.arrow([end + 8.0, 113.0], [end + 50.0, 113.0]);
    s.text(end + 66.0, 116.0, 11.0, "acid + alcohol");
    s.text(end + 18.0, 107.0, 11.0, "50%");
    add_vector_arrows(&mut s.pg);
    let q = s.question(1);
    assert!(q.contains(r"\xrightarrow{\text{50\%}}") || q.contains(r"\xrightarrow{50\%}"), "{q}");
}

/// Wales English Literature Jun 2023: who speaks stands before the first line
/// of what they say, and the speech goes on under it.
#[test]
fn a_speech_goes_on_under_its_first_line() {
    let mut s = asked(&["Read this extract from the play.", "", "", ""]);
    s.text(75.0, 110.0, 11.0, "Sheila");
    s.text(150.0, 110.0, 11.0, "I’d gone in to try something on. It was an idea of my own, and");
    s.text(150.0, 124.0, 11.0, "my mother had been against it.");
    let q = s.question(1);
    assert!(q.contains("and my mother had been against it."), "{q}");
}

/// The dash before a speech in a language paper is no minus (English Lit
/// Wales Jun 2023: "–Come on!").
#[test]
fn a_dash_before_a_word_is_a_dash() {
    assert_eq!(hyphens_as_text(r"$-\text{Come}$ on! says Keva.", &[]).as_deref(), Some("–Come on! says Keva."));
    assert_eq!(hyphens_as_text(r"the value of $-\text{V}$ here", &[]), None);
}

/// AQA Physics GCSE Jun 2024 Q1: each answer has a box of its own, drawn as
/// four strokes, to tick.
#[test]
fn an_answer_to_tick_shows_its_box() {
    for strokes in [false, true] {
        let mut s = asked(&["What is the name of our galaxy?", "", "Tick (✓) one box."]);
        for (i, t) in ["Black Eye", "Hockey Stick", "Milky Way"].iter().enumerate() {
            let y = 140.0 + 30.0 * i as f32;
            s.text(75.0, y, 11.0, t);
            if strokes {
                for (a, b) in [([230.0, y - 14.0], [250.0, y - 14.0]), ([230.0, y + 6.0], [250.0, y + 6.0]), ([230.0, y - 14.0], [230.0, y + 6.0]), ([250.0, y - 14.0], [250.0, y + 6.0])] {
                    s.stroke(&[a, b]);
                }
            } else {
                s.frame(230.0, y - 14.0, 250.0, y + 6.0);
            }
        }
        let q = s.question(1);
        assert!(q.contains("☐ Black Eye\n☐ Hockey Stick\n☐ Milky Way"), "{strokes} {q}");
    }
    let boxed = |lines: &[&str], answers: &[&str], more: &[(f32, &str)]| {
        let mut s = asked(lines);
        for (i, t) in answers.iter().enumerate() {
            let y = 140.0 + 30.0 * i as f32;
            s.text(75.0, y, 11.0, t);
            s.frame(230.0, y - 14.0, 250.0, y + 6.0);
        }
        for (y, t) in more {
            s.text(75.0, *y, 11.0, t);
        }
        s.question(1)
    };
    // A box to put a number in is shown too: the question speaks of it. Boxes
    // it says nothing of are not.
    assert!(boxed(&["Put these in order.", "", "Write a number in each box."], &["Black Eye", "Hockey Stick"], &[]).contains("☐ Black Eye\n☐ Hockey Stick"));
    assert!(!boxed(&["Name these galaxies.", "", "Write each name in full."], &["Black Eye", "Hockey Stick"], &[]).contains('☐'));
    // An answer may be a decimal (AQA Physics Jun 2022 P1 Q8).
    let q = boxed(&["What is the resolution of thermometer B?", "", "Tick (✓) one box."], &["0.1 °C", "0.4 °C", "67.0 °C"], &[]);
    assert!(q.contains("☐ 0.1 °C\n☐ 0.4 °C\n☐ 67.0 °C"), "{q}");
    // What one part says to do is not said of the next.
    let q = boxed(&["(a) Tick the word that is right.", "", "(b) Copy these words out."], &["Black Eye", "Hockey Stick"], &[]);
    assert!(!q.contains('☐'), "{q}");
}

/// Boxes one under another with a hair between them are boxes to tick too.
#[test]
fn boxes_stacked_close_are_each_a_box_to_tick() {
    let mut s = asked(&["What does the gene code for?", "", "Tick (✓) one box."]);
    for (i, t) in ["An amino acid", "A protein", "A sugar"].iter().enumerate() {
        let y = 140.0 + 22.0 * i as f32;
        s.text(75.0, y, 11.0, t);
        s.frame(230.0, y - 14.0, 250.0, y + 6.0);
    }
    let q = s.question(1);
    assert!(q.contains("☐ An amino acid\n☐ A protein\n☐ A sugar"), "{q}");
}

/// Edexcel A Biology Jun 2024 P1 Q6: the arrow under a row of flasks, with
/// what its two ends stand for, is of their figure.
#[test]
fn an_arrow_under_the_drawings_goes_with_them() {
    let page = |under: [&str; 2]| {
        let mut s = asked(&["The diagram shows five flasks."]);
        s.frame(100.0, 126.0, 430.0, 195.0);
        for x in [150.0, 210.0, 270.0, 330.0] {
            s.stroke(&[[x, 126.0], [x + 20.0, 195.0], [x + 40.0, 126.0]]);
        }
        s.text(180.0, 222.0, 11.0, "increasing concentration of starch");
        s.text(75.0, 237.0, 11.0, "no starch");
        s.arrow([125.0, 233.5], [413.0, 233.5]);
        s.text(424.0, 237.0, 11.0, "high concentration");
        s.text(75.0, 256.0, 11.0, under[0]);
        s.text(424.0, 256.0, 11.0, under[1]);
        s
    };
    let s = page(["yellow colour", "black colour"]);
    assert!(holds(&s.drawn(), [100.0, 126.0, 510.0, 256.0]), "{:?}", s.drawn());
    assert!(!s.question(1).contains("colour"), "{}", s.question(1));
    // A sentence under the arrow is the question's.
    let s = page(["The colour of each flask was noted by a student.", ""]);
    assert!(s.question(1).contains("was noted by a student."), "{}", s.question(1));
}

/// OCR English Language (EAL) transcripts: speakers named by one letter.
#[test]
fn a_turn_of_a_speaker_named_by_one_letter_runs_on() {
    let mut s = asked(&["Read this transcript.", "", "", "", "", ""]);
    s.text(75.0, 110.0, 11.0, "S:");
    s.text(105.0, 110.0, 11.0, "I went to the market with my mother on the Saturday morning and we");
    s.text(105.0, 124.0, 11.0, "bought some apples there.");
    s.text(75.0, 138.0, 11.0, "T:");
    s.text(105.0, 138.0, 11.0, "And did you like them?");
    let q = s.question(1);
    assert!(q.contains("and we bought some apples there."), "{q}");
    assert!(!q.contains("there. T:"), "{q}");
}

/// CAIE Biology Jun 2021 P5 Q2: χ² = Σ(O − E)²/E beside what its letters are.
#[test]
fn a_formula_comes_before_the_key_beside_it() {
    let mut s = asked(&["The equation is:", "", "", "", "", "", "Use it."]);
    s.text(200.0, 122.0, 11.0, "x = O + E");
    s.text(423.0, 108.0, 11.0, "O = observed result");
    s.text(423.0, 120.0, 11.0, "E = expected result");
    s.text(423.0, 136.0, 11.0, "x = sum of both");
    let q = s.question(1);
    let at = |t: &str| q.find(t).unwrap_or_else(|| panic!("{t} {q}"));
    assert!(at(r"= \mathrm{O} +") < at("observed") && at("observed") < at("expected") && at("expected") < at("sum of both") && at("sum of both") < at("Use it"), "{q}");
}

/// The text after a boxed source is not of it, close as it stands.
#[test]
fn the_edge_of_a_box_sets_its_text_apart() {
    let page = |boxed: bool| {
        let mut s = asked(&["Read what Ella says about her work.", "I like working with animals because", "they never answer back.", "Explain what Ella means by this."]);
        if boxed {
            s.frame(66.0, 84.0, 460.0, 113.0);
        }
        s.question(1)
    };
    assert!(page(true).contains("back.\n\nExplain what Ella"), "{}", page(true));
    assert!(!page(false).contains("back.\n\nExplain"), "{}", page(false));
}

/// Edexcel Geography Jun 2022 P1: a picture's name printed under it reads as
/// that of the next picture. Only the lines of the name go before it (CAIE
/// Biology P5 Jun 2021 Q1).
#[test]
fn a_name_under_its_picture_goes_over_it_when_another_follows() {
    let page = |under: &str| {
        let mut s = asked(&["Study Figures 1a and 1b."]);
        s.text(200.0, 316.0, 11.0, "Figure 1a");
        s.text(75.0, 330.0, 11.0, under);
        s.text(200.0, 616.0, 11.0, "Figure 1b");
        let pages = layout_document(vec![s.pg.clone()]);
        let map = build_layout_map(&pages);
        let figures = [(0, [100.0, 100.0, 400.0, 300.0]), (0, [100.0, 400.0, 400.0, 600.0])];
        crate::layout::question_body_with_figures(&pages, &map.questions[0], &figures).text
    };
    let q = page("The students measured the river at five places.");
    let at = |t: &str| q.find(t).unwrap_or_else(|| panic!("{t} {q}"));
    assert!(at("Figure 1a") < at("The students measured"), "{q}");
    assert!(at("Study Figures") < at("Figure 1a"), "{q}");
    // "Figure 1b shows …" opens a sentence: it stays where it is.
    let mut s = asked(&["Study the map."]);
    s.text(75.0, 316.0, 11.0, "Figure 1b shows how the river changed.");
    let pages = layout_document(vec![s.pg.clone()]);
    let map = build_layout_map(&pages);
    let figures = [(0, [100.0, 100.0, 400.0, 300.0]), (0, [100.0, 400.0, 400.0, 600.0])];
    let q = crate::layout::question_body_with_figures(&pages, &map.questions[0], &figures).text;
    assert!(q.find(FIGURE_PLACEHOLDER) < q.find("Figure 1b shows"), "{q}");
}

/// AQA Physics Jun 2024 P1F Q6 and Chemistry Jun 2022 P1 Q7: the lines of a
/// sentence with a gap in it stand far apart.
#[test]
fn a_sentence_goes_on_to_its_gap() {
    let page = |first: &str, second: &str| {
        let mut s = asked(&["Complete the sentences.", ""]);
        s.text(75.0, 140.0, 11.0, first);
        s.text(75.0, 170.0, 11.0, second);
        s.question(1)
    };
    let q = page("When sunlight shines on a red flower, the red light", "is ..................... .");
    assert!(q.contains("the red light is ......"), "{q}");
    let q = page("This means that the mass of a nanoparticle catalyst that is needed to have the same effect", "as the same catalyst made of normal sized particles is ..................... .");
    assert!(q.contains("same effect as the same catalyst"), "{q}");
    // Two entries of a list to complete are two.
    let q = page("the colour of the flower", "is ..................... .");
    assert!(q.contains("flower is ....") || q.contains("flower\nis ....") || q.contains("flower\n\nis ...."), "{q}");
    let q = page("Name of the gas", "water in the flask turns .....................");
    assert!(!q.contains("gas water"), "{q}");
}

fn typed(s: &mut Sheet, x: f32, base: f32, t: &str) -> f32 {
    let from = s.pg.glyphs.len();
    let end = s.text(x, base, 11.0, t);
    for g in &mut s.pg.glyphs[from..] {
        g.mono = true;
        g.font = "CourierNew".into();
    }
    end
}

/// AQA Computer Science 2023 P1 Q13: "o" of a typewriter's face for a bullet.
#[test]
fn a_typewriters_o_before_words_is_a_bullet() {
    let mut s = asked(&["If both these checks are passed:", "", "", "", "Then stop."]);
    typed(&mut s, 90.0, 94.0, "o");
    s.text(108.0, 94.0, 11.0, "mark the challenge as being met");
    typed(&mut s, 90.0, 108.0, "o");
    s.text(98.0, 108.0, 11.0, "display the details");
    let end = s.text(75.0, 122.0, 11.0, "The name ");
    let end = typed(&mut s, end, 122.0, "o");
    s.text(end + 3.0, 122.0, 11.0, "is used here.");
    round_letter_bullets(&mut s.pg.glyphs);
    let q = s.question(1);
    assert!(q.contains("◦ mark the challenge") && q.contains("◦ display the details"), "{q}");
    assert!(q.contains("The name `o` is used"), "{q}");
}

/// CIE Computer Science Nov 2020 P4 Q3: a sentence that opens with words, or
/// ends with its stop after a name, is no line of a program.
#[test]
fn a_sentence_with_a_name_in_code_is_no_program() {
    let mut s = asked(&["Write the program.", "", "", "", ""]);
    let end = s.text(75.0, 94.0, 11.0, "The function ");
    let end = typed(&mut s, end, 94.0, "Substring(Variable,Start,NumberOfCharacters)");
    s.text(end + 3.0, 94.0, 11.0, "is used.");
    s.text(75.0, 122.0, 11.0, "Declare the quiz object and store it in the first element of the array, that is in");
    let end = typed(&mut s, 75.0, 136.0, "QuizBank");
    s.text(end, 136.0, 11.0, ".");
    // (Eduqas Computer Science Jun 2018 C2 Q1.)
    s.text(75.0, 164.0, 11.0, "Explain the significance and implication of the plus symbol in the attribute");
    let end = typed(&mut s, 75.0, 178.0, "+success() : Boolean");
    s.text(end + 3.0, 178.0, 11.0, "in the class drawn above.");
    let q = s.question(1);
    assert!(q.contains("in the attribute `+success() : Boolean` in the class"), "{q}");
    assert!(q.contains("The function `Substring(Variable,Start,NumberOfCharacters)` is used."), "{q}");
    assert!(q.contains("that is in `QuizBank`."), "{q}");
    assert!(!q.contains("```"), "{q}");
}

/// The same paper: two classes, one over the other, joined by a line.
#[test]
fn classes_joined_one_over_another_are_one_picture() {
    let page = |joined: bool| {
        let mut s = asked(&["The class diagram shows parts of these classes."]);
        for (top, name) in [(120.0, "Quiz"), (260.0, "Question")] {
            for y in [top, top + 20.0, top + 60.0, top + 90.0] {
                s.stroke(&[[80.0, y], [514.0, y]]);
            }
            for x in [80.0, 514.0] {
                s.stroke(&[[x, top], [x, top + 90.0]]);
            }
            typed(&mut s, 270.0, top + 14.0, name);
            typed(&mut s, 86.0, top + 36.0, "Name : STRING");
            typed(&mut s, 86.0, top + 50.0, "Level : STRING");
            typed(&mut s, 86.0, top + 76.0, "Constructor()");
        }
        if joined {
            s.stroke(&[[297.0, 222.0], [297.0, 260.0]]);
            s.stroke(&[[291.0, 216.0], [297.0, 210.0], [303.0, 216.0], [297.0, 222.0], [291.0, 216.0]]);
        }
        s.text(75.0, 380.0, 11.0, "(a) Explain what is meant by containment.");
        s
    };
    let s = page(true);
    assert!(holds(&s.drawn(), [80.0, 120.0, 514.0, 350.0]), "{:?}", s.drawn());
    let q = s.question(1);
    assert!(!q.contains("STRING") && q.contains("Explain what is meant"), "{q}");
    // Two listings, each in its box, are text.
    let q = page(false).question(1);
    assert!(q.contains("STRING"), "{q}");
}

/// Edexcel Physics Jun 2024 P1F Q5: the answers are rows, each in its frame,
/// under the names of their columns.
#[test]
fn rows_to_choose_from_say_what_each_column_holds() {
    let table = "|  | can transfer energy | can transfer air |\n| --- | --- | --- |";
    let mut kept: Vec<String> = ["Which row is right?", table, "A yes\tyes", "B yes\tno", "C no\tyes", "D no\tno"].map(String::from).to_vec();
    rows_as_options(&mut kept);
    assert_eq!(kept[1..3], ["A can transfer energy: yes; can transfer air: yes", "B can transfer energy: yes; can transfer air: no"]);
    assert_eq!(kept.len(), 5);
    // Rows that hold more than the columns name stay a table's.
    let mut kept: Vec<String> = [table, "A yes\tyes\tno", "B yes\tno", "C no\tyes"].map(String::from).to_vec();
    rows_as_options(&mut kept);
    assert_eq!(kept.len(), 4);
}

/// AQA Business Jun 2022 Q2: "0 2" again before the item it goes on with.
#[test]
fn a_question_number_printed_again_before_a_source_is_no_text() {
    let mut s = asked(&["Read the item.", "", "(a) State one reason for this."]);
    s.text(50.0, 200.0, 11.0, "0 1");
    s.faced(75.0, 200.0, 11.0, BOLD, false, true, "Item B: Skate4U Ltd");
    s.text(75.0, 230.0, 11.0, "(b) Explain what the shop should do.");
    let q = s.question(1);
    assert!(q.contains("Item B: Skate4U Ltd") && !q.contains("0 1") && !q.contains("01"), "{q}");
}

/// What is printed beside the line for an answer: a label of that line, but
/// "Explain your answer" (AQA Chemistry Jun 2022 P1 Q4).
#[test]
fn what_to_do_beside_an_answer_line_is_kept() {
    for (t, kept) in [("Explain your answer", true), ("Explain why", true), ("State at room temperature", false), ("State of matter", false), ("Explain what the checksum is for", false)] {
        assert_eq!(says_what_to_do(t), kept, "{t}");
    }
}

/// Edexcel Geography Jun 2022 P1: "Named example" over the dotted lines.
#[test]
fn a_label_over_dotted_lines_is_the_answers() {
    let page = |label: &str| {
        let mut s = asked(&["Explain one cause of the flood."]);
        s.text(75.0, 125.0, 11.0, label);
        for k in 0..4 {
            s.text(75.0, 145.0 + 20.0 * k as f32, 11.0, &".".repeat(140));
        }
        s.question(1)
    };
    assert!(!page("Named example").contains("Named example"), "{}", page("Named example"));
    assert!(page("Use the map to help you.").contains("Use the map"), "{}", page("Use the map to help you."));
}

/// Two rows of words to choose from stay one box; a sentence broken by the
/// room left for its gap is no new paragraph.
#[test]
fn rows_of_words_to_choose_from_stay_together() {
    let mut s = asked(&["Choose from these words.", "", "", "", "", "Use each word once."]);
    s.text(100.0, 110.0, 11.0, "breathing");
    s.text(220.0, 110.0, 11.0, "digestion");
    s.text(150.0, 130.0, 11.0, "osmosis");
    s.text(260.0, 130.0, 11.0, "respiration");
    let q = s.question(1);
    let row = q.lines().position(|l| l.contains("breathing")).unwrap();
    assert!(q.lines().nth(row + 1).is_some_and(|l| l.contains("osmosis")), "{q}");
}

/// Edexcel Physics Jun 2019 as a copy whose print is all outlines: the code at
/// the foot of each page and the bars over it, read off the picture.
#[test]
fn the_code_at_the_foot_of_a_scanned_page_is_no_text() {
    let line = |y: f32, t: &str| crate::ocr::OcrLine {
        words: t.split(' ').enumerate().map(|(k, w)| crate::ocr::OcrWord { text: w.into(), bbox: [200.0 + 40.0 * k as f32, y, 230.0 + 40.0 * k as f32, y + 10.0] }).collect(),
    };
    let mut lp = layout_page(&Sheet::new().pg);
    set_ocr_lines(&mut lp, &[line(100.0, "P 5 A 21 is a prime"), line(400.0, "A mass hangs from a spring."), line(790.0, "I 11 Ill I"), line(805.0, "P 58360 AOI 228"), line(815.0, "P 5836 0 A 0428")], 1.0);
    let text: Vec<&str> = lp.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(text, ["P 5 A 21 is a prime", "A mass hangs from a spring."]);
}

/// AQA Chemistry Jun 2022 P1 Q4: how to mark the answer is drawn in the room
/// left between two brackets.
#[test]
fn a_ring_between_brackets_is_a_sign_of_its_line() {
    let mut s = Sheet::new();
    let open = s.text(75.0, 80.0, 11.0, "Circle (");
    let end = s.text(open, 80.0, 11.0, "      ");
    s.text(end, 80.0, 11.0, ") the correct answer.");
    ring(&mut s, 0.5 * (open + end), 76.0, 5.0);
    let k = s.pg.paths.len() - 1;
    s.pg.curves.insert(k, Default::default());
    add_ring_sign(&mut s.pg);
    assert_eq!(s.lines(), ["Circle (◯) the correct answer."]);
}

/// Eduqas Computer Science Jun 2018 C2 Q5: a line under a bullet's words goes
/// on with them, though the line above it breaks early.
#[test]
fn a_line_under_the_words_of_a_bullet_goes_on() {
    let mut s = asked(&["Open the file and complete the code.", "", "", "", "", "", "The program will be used by the shop every day of the week from morning to evening."]);
    s.text(75.0, 110.0, 11.0, "•");
    s.text(92.0, 110.0, 11.0, "Read through the code and make yourself familiar with it");
    s.text(75.0, 124.0, 11.0, "•");
    s.text(92.0, 124.0, 11.0, "The file contains some incomplete code, which is intended to allow");
    s.text(92.0, 138.0, 11.0, "StarLight Coffee to store customers");
    let q = s.question(1);
    assert!(q.contains("intended to allow StarLight Coffee"), "{q}");
}

/// The code of a listing: letters all of one width.
fn mono(s: &mut Sheet, x: f32, base: f32, t: &str) -> f32 {
    let mut at = x;
    for ch in t.chars() {
        if ch != ' ' {
            s.glyph(ch, at, base, 11.0);
            let g = s.last();
            (g.font, g.mono, g.x0, g.x1, g.lx1) = ("CourierNew".into(), true, at + 0.4, at + 6.2, at + 6.6);
        }
        at += 6.6;
    }
    at
}

/// OCR Computer Science AS Jun 2025 P2 Q5 and A-level Jun 2022 P1 Q5: the gaps
/// of a function to complete are set in the type of the text.
#[test]
fn a_program_to_complete_keeps_its_gaps() {
    let mut s = asked(&["Complete the function.", "", "", "", "", "", "", "", "", ""]);
    let dots = ".".repeat(30);
    let end = mono(&mut s, 75.0, 106.0, "function search(array, ");
    let end = s.text(end, 106.0, 11.0, &dots);
    s.text(end, 106.0, 11.0, ")");
    mono(&mut s, 88.2, 122.0, "if array[counter] == value then");
    let end = mono(&mut s, 101.4, 138.0, "return ");
    s.text(end, 138.0, 11.0, &dots);
    mono(&mut s, 88.2, 154.0, "endif");
    s.text(88.2, 170.0, 11.0, &dots);
    mono(&mut s, 75.0, 186.0, "endfunction");
    let q = s.question(1);
    let program = q.split("```").nth(1).unwrap_or_default().trim().replace(&dots, "…");
    assert_eq!(program, "function search(array, …)\n  if array[counter] == value then\n    return …\n  endif\n  …\nendfunction", "{q}");
}

/// The answer to what a program puts out is no line of it.
#[test]
fn a_line_to_answer_under_a_program_is_not_of_it() {
    let mut s = asked(&["What does this program print?", "", "", "", "", ""]);
    mono(&mut s, 75.0, 106.0, "x = 1");
    mono(&mut s, 75.0, 120.0, "print(x)");
    s.text(75.0, 150.0, 11.0, &".".repeat(140));
    assert!(!s.question(1).contains("...."), "{}", s.question(1));
}

/// CIE English Language Jun 2022 P1 Q2: the parts are the words asked about.
#[test]
fn a_part_that_is_a_word_keeps_it() {
    assert_eq!(asked_word("(i) endless ........................ [1]").as_deref(), Some("(i) endless [1]"));
    assert_eq!(asked_word("(ii) Answer ........................ [1]"), None);
    assert_eq!(asked_word("(ii) the engine runs on fuel ........................ [1]"), None);
}

/// CIE English Language Nov 2021 P1 Q2: a word that reaches under its line is
/// underlined, and nothing is drawn over the next line; Eduqas English
/// Language Jun 2022 C1 Q1: so is a phrase whose rule ends over a word space.
#[test]
fn an_underline_is_of_the_word_it_is_under() {
    let mut s = asked(&["", "pressed the thought of cucumber peel across my eyes", ""]);
    let x = s.text(75.0, 80.0, 11.0, "By midday I was ");
    let end = s.text(x, 80.0, 11.0, "parched");
    s.text(end, 80.0, 11.0, ". Water rose up and wrapped");
    s.stroke(&[[x, 81.6], [end, 81.6]]);
    let q = s.question(1);
    assert!(q.contains(r"\underline{\text{parched}}") && !q.contains("overline") && q.contains("the thought of cucumber peel"), "{q}");

    let mut s = asked(&["", "", ""]);
    let end = s.text(75.0, 80.0, 11.0, "yeah we did it all");
    s.text(end, 80.0, 11.0, " and my bags were packed");
    s.stroke(&[[75.0, 81.4], [end, 81.4]]);
    // (The word space of the next line stands under the end of the rule.)
    let gap = s.text(75.0, 91.0, 11.0, "to go before I it");
    s.text(gap, 91.0, 11.0, " left and said so");
    let q = s.question(1);
    assert!(q.contains(r"\underline{\text{yeah we did it all}}"), "{q}");
    // A rule under the heads of columns is no underline of theirs.
    let mut s = asked(&["", "", ""]);
    s.text(75.0, 80.0, 11.0, "OrderID");
    s.text(180.0, 80.0, 11.0, "Customer");
    s.text(290.0, 80.0, 11.0, "Delivered");
    s.stroke(&[[75.0, 81.6], [340.0, 81.6]]);
    s.text(75.0, 110.0, 11.0, "State the key of this table.");
    let q = s.question(1);
    assert!(!q.contains("underline") && q.contains("OrderID\tCustomer\tDelivered"), "{q}");
}

/// Eduqas English Language Jun 2022 C1 Q1: a note's number may stand a word
/// space before it.
#[test]
fn the_number_of_a_note_is_raised() {
    let mut s = asked(&["Read the text and answer the question.", "", "", "", ""]);
    let end = s.text(75.0, 112.0, 7.7, "1");
    s.text(end, 116.0, 11.0, " florid: elaborate and colourful");
    assert!(s.question(1).contains(r"${}^{1}\text{florid}$"), "{}", s.question(1));
}

/// Edexcel Physics Jun 2020 P2 Q17: energy levels, each stroke with its value.
#[test]
fn energy_levels_are_one_picture() {
    let mut s = asked(&["The diagram shows some energy levels of an atom.", ""]);
    for (y, v) in [(130.0, "-0.54 eV"), (150.0, "-0.85 eV"), (175.0, "-1.51 eV"), (215.0, "-3.39 eV")] {
        s.stroke(&[[200.0, y], [260.0, y]]);
        s.text(266.0, y + 3.5, 11.0, v);
    }
    s.text(75.0, 260.0, 11.0, "Calculate the frequency of the light.");
    let page = layout_page(&s.pg);
    assert!(page.figures.iter().any(|r| r[0] <= 200.0 && r[1] <= 130.0 && r[2] >= 290.0 && r[3] >= 214.0), "{:?}", page.figures);
    let q = s.question(1);
    assert!(!q.contains("0.85") && q.contains("Calculate the frequency"), "{q}");
}

/// CIE Science Nov 2023 P3 Q9: "← increasing frequency" over a table's row.
#[test]
fn an_arrow_in_a_heading_is_kept() {
    let mut s = asked(&["The table shows part of the spectrum.", "", "", "", "", ""]);
    for y in [110.0, 130.0, 150.0] {
        s.stroke(&[[75.0, y], [375.0, y]]);
    }
    s.text(200.0, 124.0, 11.0, "increasing frequency");
    s.stroke(&[[110.0, 120.0], [180.0, 120.0]]);
    s.stroke(&[[110.0, 120.0], [116.0, 117.0], [116.0, 123.0], [110.0, 120.0]]);
    let head = s.pg.paths.last_mut().unwrap();
    (head.filled, head.stroked) = (true, false);
    add_heading_arrows(&mut s.pg);
    let signs: Vec<char> = s.pg.glyphs.iter().map(|g| g.ch).filter(|c| matches!(c, '←' | '→')).collect();
    assert_eq!(signs, ['←']);
}

/// AQA Media Studies Jun 2023 Q3 and Q4: the figure on the page between two
/// questions belongs to the one that names it.
#[test]
fn a_source_the_next_question_names_is_that_ones() {
    let first = asked(&["Name one newspaper that is owned by a trust.", ""]);
    let mut source = Sheet::new();
    source.pg.page = 1;
    source.faced(75.0, 80.0, 11.0, BOLD, false, true, "Figure 1");
    source.text(75.0, 100.0, 11.0, "Amazon shop story in the Daily Mirror, Friday 5 March 2021");
    source.pg.images.push([100.0, 130.0, 400.0, 500.0]);
    let mut second = Sheet::new();
    second.pg.page = 2;
    second.faced(50.0, 80.0, 11.0, BOLD, false, true, "2");
    second.text(75.0, 80.0, 11.0, "Look at Figure 1. How does the front page appeal to its readers?");
    second.faced(520.0, 110.0, 11.0, BOLD, false, true, "[20]");
    let pages = layout_document(vec![first.pg, source.pg, second.pg]);
    let map = build_layout_map(&pages);
    let text = |n: u32| question_body(&pages, map.questions.iter().find(|q| q.number == n).unwrap()).text;
    assert!(!text(1).contains("Daily Mirror") && text(2).contains("Daily Mirror"), "{}\n---\n{}", text(1), text(2));
}

/// AQA Economics Jun 2024 P1: whose figures an extract gives is said under it.
#[test]
fn the_source_of_an_extract_is_no_notice() {
    for (t, notice) in [("Source: News reports, 2022", false), ("Source: OECD & WHO, 2022", false), ("Turn over for the next question", true), ("Write the number of the question you have chosen to answer.", true)] {
        assert_eq!(NAVIGATION_RE.is_match(t), notice, "{t}");
    }
}

/// AQA Sociology Jun 2023 P1 Q4: sentences that each end where the column does
/// are one paragraph.
#[test]
fn sentences_that_fill_their_lines_are_one_paragraph() {
    let s = asked(&[
        "There are differences in patterns of achievement between groups of pupils in schools.",
        "These differences can be based on class, gender or ethnicity, or a mixture of these.",
        "Some sociologists argue that cultural factors are the main explanation for differences",
        "in achievement. Differences in the home may mean that some groups find it easier to",
        "do well.",
    ]);
    let q = s.question(1);
    assert!(q.contains("in schools. These differences") && q.contains("of these. Some sociologists"), "{q}");
}

/// AQA Spanish Jun 2023 P1 Q8: a text with gaps goes on with a name.
#[test]
fn a_text_with_gaps_goes_on_with_a_name() {
    let mut s = asked(&["Ricky mostró su apoyo a los artistas que van a cantar por la paz y por los derechos en", "Venezuela.", ""]);
    s.text(75.0, 110.0, 11.0, "El evento tiene");
    s.frame(160.0, 98.0, 200.0, 114.0);
    s.text(206.0, 110.0, 11.0, "millones de dólares para la ayuda que va a llegar al país.");
    add_sentence_boxes(&mut s.pg);
    let q = s.question(1);
    assert!(q.contains("los derechos en Venezuela."), "{q}");
}
