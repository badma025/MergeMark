//! Which lines of a page run on from the line above them.
//!
//! A paper breaks its sentences where its column ends; a card is as wide as
//! the window it is shown in, so a break kept from the page falls in the
//! middle of a line. A line runs on when it stands in its paragraph's column,
//! one line's pitch below the line before, and that line was full: its next
//! word would not have fitted. Verse, lists, addresses and code break their
//! lines short of the column, and keep them. So does a text whose lines the
//! paper counts, for its questions name them.

use crate::layout::{breaks_at_hyphen, is_space_char, plain_line, LayoutLine, PageGlyphs};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// What a line's print says about where it breaks.
struct Shape {
    /// Where its text starts, past the labels before it.
    text_x0: f32,
    /// Where its text ends, short of an allocation at the right.
    text_x1: f32,
    /// Where its later columns start: "BOATSWAIN  Down with the topmast".
    hangs: Vec<f32>,
    /// The size of its text, its label's aside.
    size: f32,
    /// The width of its first word.
    first: f32,
    words: usize,
    /// It opens with a label of its own: a part, a bullet, an option.
    labelled: bool,
    /// It closes with an allocation.
    closed: bool,
    /// Whether its first and last letters are bold.
    bold: [bool; 2],
    /// Whether its text is, all of it.
    heading: bool,
}

static MARKS_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\**[\[(](?:Total\s*[:=]?\s*)?\d{1,3}(?:\s*\+\s*\d{1,3})*(?:\s*(?:marks?|QER))?[\])]\**$").unwrap());

fn shape(pg: &PageGlyphs, line: &LayoutLine) -> Option<Shape> {
    static LABEL_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:(?:\(?[a-z]{1,4}\)|\(?\d{1,2}[.)]\)?|\([A-Z]\))\*?|\d{1,2}\*|\*\d{1,2}|[•●▪■◦○▸►✓✗*]|[–−-])$").unwrap());
    static LETTER_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:[A-Z][.):]?|\d{1,2}|\.|[a-z][.)]|[ivx]{1,4}[.)]?)$").unwrap());
    let t = line.text.trim();
    // (A line of code by its own, not one that opens with a name, nor the
    // name a sentence ends in: "… in the first element in / `QuizBank`.")
    let listing = t.starts_with('`') && !t.ends_with("`.") && t.split('`').step_by(2).flat_map(str::split_whitespace).all(|w| !w.contains(char::is_alphanumeric));
    if line.code || t.is_empty() || listing || t.starts_with('|') || t.contains(['\u{FFFC}', '│']) {
        return None;
    }
    let mut cells: Vec<&str> = t.split('\t').map(str::trim).filter(|c| !c.is_empty()).collect();
    let closed = cells.last().is_some_and(|c| MARKS_RE.is_match(&plain_line(c)));
    if closed {
        cells.pop();
    }
    // (A label set off in a column of its own: "0 6 . 3", "(b)", or who
    // speaks: "YERMA", "Urbano:".)
    static LEAD_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\**(?:[\d .]{1,9}|(?:Either|Or|EITHER|OR)|(?:\d{1,2}\s*)?(?:\(?[a-z]{1,4}\)\s*)+|[A-Z]:?|\p{Lu}{2,}(?:[ -]\p{Lu}{2,})?:?|\p{Lu}[\p{L}’'-]+:|[•●▪■◦○▸►–−-])\**$").unwrap());
    // (Or a name in the margin of what is said: "Sheila  I'd gone in to try
    // something on. …")
    static NAME_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\**\p{Lu}[\p{L}’'.-]*(?: [\p{L}’'.-]+){0,2}\**$").unwrap());
    if cells.len() == 2 && NAME_RE.is_match(cells[0]) && cells[1].split_whitespace().count() >= 6 {
        cells.remove(0);
    }
    while cells.len() > 1 && LEAD_RE.is_match(cells[0]) {
        cells.remove(0);
    }
    if cells.len() != 1 {
        return None;
    }
    // Its words, by the gaps between them: (text, where it starts, where it ends).
    let s = line.size.max(4.0);
    if line.glyphs.is_empty() {
        // (Read off a picture of the page: words as wide as their letters.)
        let body: Vec<&str> = cells[0].split_whitespace().collect();
        let each = (line.x1 - line.x0) / cells[0].chars().count().max(1) as f32;
        let start = body.iter().take(body.len() - 1).take(7).take_while(|w| LABEL_RE.is_match(w)).count();
        let before: usize = body[..start].iter().map(|w| w.chars().count() + 1).sum();
        let first = body[start].chars().count() as f32 * each;
        return Some(Shape { text_x0: line.x0 + before as f32 * each, text_x1: line.x1, hangs: Vec::new(), size: line.size, first, words: body.len() - start, labelled: start > 0, closed, bold: [false; 2], heading: false });
    }
    let mut glyphs: Vec<_> = line.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| !is_space_char(g.ch)).collect();
    glyphs.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut words: Vec<(String, f32, f32)> = Vec::new();
    let mut last = f32::MIN;
    for g in &glyphs {
        match words.last_mut() {
            Some(w) if g.lx0 - last <= 0.14 * s => {
                w.0.push(g.ch);
                w.2 = w.2.max(g.x1);
            }
            _ => words.push((g.ch.to_string(), g.x0, g.x1)),
        }
        last = last.max(g.lx1);
    }
    let mut end = words.len();
    if closed {
        // (The allocation's own words, "[3 marks]", stand past the widest gap.)
        end = (1..words.len()).max_by(|&a, &b| (words[a].1 - words[a - 1].2).total_cmp(&(words[b].1 - words[b - 1].2)))?;
    }
    // (« stands off from the word it opens.)
    while words.len() > 1 && words.iter().take(end.saturating_sub(1)).any(|w| w.0 == "«") {
        let k = words.iter().position(|w| w.0 == "«").unwrap_or(0);
        if k + 1 >= end {
            break;
        }
        let next = words.remove(k + 1);
        words[k] = (format!("«{}", next.0), words[k].1, next.2);
        end -= 1;
    }
    let mut start = 0;
    while start + 1 < end && start < 7 {
        let gap = words[start + 1].1 - words[start].2;
        let choice = matches!(words[start].0.as_str(), "Either" | "Or" | "EITHER" | "OR") && LABEL_RE.is_match(&words[start + 1].0);
        if !(choice || LABEL_RE.is_match(&words[start].0) || gap > 0.55 * s && LETTER_RE.is_match(words[start].0.trim_start_matches('*'))) {
            break;
        }
        start += 1;
    }
    let body = words.get(start..end).filter(|b| !b.is_empty())?;
    let bold = [glyphs.iter().find(|g| g.ch.is_alphanumeric()), glyphs.iter().rev().find(|g| g.ch.is_alphanumeric())].map(|g| g.is_some_and(|g| g.bold));
    let heading = glyphs.iter().filter(|g| g.x0 >= body[0].1 - 0.5 && g.ch.is_alphanumeric()).all(|g| g.bold);
    // (A quotation's lines start under its first letter, and a sentence can
    // open with "A", which is no label: "12  A converging lens …".)
    let quoted = glyphs.windows(2).find(|w| w[0].x0 >= body[0].1 - 0.5 && matches!(w[0].ch, '“' | '‘' | '"' | '«')).filter(|w| w[0].x0 <= body[0].1 + 0.5).map(|w| w[1].x0);
    let article = words[..start].last().filter(|w| w.0 == "A").map(|w| w.1);
    let hangs = (1..body.len().min(5)).filter(|&k| body[k].1 - body[k - 1].2 > 0.4 * s).map(|k| body[k].1).chain([body[0].1]).chain(quoted).chain(article).collect();
    let mut sizes: Vec<f32> = glyphs.iter().filter(|g| g.x0 >= body[0].1 - 0.5 && g.x1 <= body[body.len() - 1].2 + 0.5).map(|g| g.size).collect();
    sizes.sort_by(f32::total_cmp);
    let size = sizes.get(sizes.len() / 2).copied().unwrap_or(line.size);
    Some(Shape { text_x0: body[0].1, text_x1: body[body.len() - 1].2, hangs, size, first: body[0].2 - body[0].1, words: body.len(), labelled: start > 0, closed, bold, heading })
}

/// The end of a sentence, or of what introduces a list.
fn ends_statement(t: &str) -> bool {
    let t = t.trim_end().trim_end_matches(['*', '$', ')', '”', '’', '"', '\'']);
    t.ends_with(['.', '?', '!', ':']) && !t.ends_with("...")
}

/// The first letter of a line's text, its delimiters aside.
fn first_letter(t: &str) -> Option<char> {
    t.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '(' | '«' | '‘' | '“' | '"' | '\'')).chars().next()
}

/// Each line that runs on from one above it, with that line (indices into
/// `lines`, a page's body lines from its top).
pub(crate) fn flowing_lines(pg: &PageGlyphs, lines: &[LayoutLine], numbered: &BTreeMap<usize, u32>) -> BTreeMap<usize, usize> {
    let mut shapes: Vec<Option<Shape>> = lines.iter().map(|l| shape(pg, l)).collect();
    // A number that opens no list ("à partir des années / 70. Ce qui …") is
    // a word of its sentence.
    static NUMBERED_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(\d{1,2})\.\s+\S").unwrap());
    let numbers: Vec<Option<u32>> = lines.iter().map(|l| NUMBERED_RE.captures(l.text.trim()).and_then(|c| c[1].parse().ok())).collect();
    for i in 0..lines.len() {
        let Some(n) = numbers[i].filter(|&n| n > 3 && !numbers.iter().any(|o| *o == Some(n - 1) || *o == Some(n + 1))) else { continue };
        if let Some(s) = shapes[i].as_mut().filter(|s| s.text_x0 - lines[i].x0 <= (0.35 * lines[i].size) + 0.62 * lines[i].size * (n.to_string().len() + 1) as f32) {
            s.labelled = false;
            s.first = 0.62 * lines[i].size * (n.to_string().len() + 1) as f32;
            s.text_x0 = lines[i].x0;
        }
    }
    // (A text whose lines are counted, some way past the last number too.)
    let counted = |i: usize| {
        let ys = numbered.keys().filter_map(|&k| lines.get(k)).map(|l| (l.y0 + l.y1) * 0.5);
        let (top, foot) = ys.fold((f32::MAX, f32::MIN), |a, y| (a.0.min(y), a.1.max(y)));
        let reach = 6.0 * lines[i].size.max(4.0);
        // (Not the smaller print under it that names its source.)
        let alike = numbered.keys().filter_map(|&k| lines.get(k)).any(|l| (l.size - lines[i].size).abs() <= 1.0);
        alike && lines[i].baseline > top - reach && lines[i].baseline < foot + reach
    };
    // (Verse and the turns of a conversation keep their lines, which its
    // questions count. Prose as wide as the page runs on, each number before
    // the words its line opens with.)
    let prose = {
        let of: Vec<usize> = (0..lines.len()).filter(|&i| shapes[i].as_ref().is_some_and(|s| s.words >= 5) && counted(i)).collect();
        let right = of.iter().map(|&i| lines[i].x1).fold(f32::MIN, f32::max);
        let share = |n: usize| n as f32 / of.len().max(1) as f32;
        let small = of.iter().filter(|&&i| lines[i].text.trim().starts_with(|c: char| c.is_lowercase())).count();
        let full = of.iter().filter(|&&i| right - lines[i].x1 <= 0.12 * (right - lines[i].x0)).count();
        let long = of.iter().filter(|&&i| plain_line(&lines[i].text).chars().count() >= 70).count();
        of.len() >= 4 && share(small) >= 0.4 && share(full) >= 0.6 && share(long) >= 0.6
    };
    let counted = |i: usize| !prose && counted(i);
    // The usual pitch of the page's lines.
    let mut pitches: Vec<f32> = Vec::new();
    // Each line and the one it stands under.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    // (Set far apart, and whether for what is to be written in them.)
    let mut apart: Vec<(usize, usize, bool)> = Vec::new();
    // (Fractions in both lines set them far apart: "… separation d/3 and is
    // made with a / dielectric of relative permittivity ε/3.")
    let goes_over = |a: &LayoutLine, b: &LayoutLine| {
        let tall = |l: &LayoutLine| l.y1 - l.y0 > 1.5 * l.size.max(4.0) && l.text.contains("\\frac");
        tall(a) && tall(b) && LEANS_RE.is_match(a.text.trim()) && b.text.trim().starts_with(|c: char| c.is_lowercase())
    };
    // (Or one in either sets them further apart than lines of words, "Show
    // that when m₁/m₂ is 12, N loses about 30% of its initial kinetic energy /
    // in the collision.")
    let tall_between = |a: &LayoutLine, b: &LayoutLine| {
        let s = b.size.max(4.0);
        let tall = |l: &LayoutLine| l.y1 - l.y0 > 1.5 * s;
        (tall(a) || tall(b)) && b.y0 - a.y1 <= 0.9 * s && !ends_statement(&a.text) && first_letter(b.text.trim()).is_some_and(|c| c.is_lowercase())
    };
    static GAP_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[.…]{5,}|_{3,}").unwrap());
    // (Or for the boxes drawn in it.)
    let boxed = |l: &LayoutLine| l.text.contains(r"\square") || l.text.contains('□');
    static STARTS_WORD_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:\p{Ll}{2,}|[aeoy])\b").unwrap());
    for (i, b) in lines.iter().enumerate() {
        let Some(sb) = &shapes[i] else { continue };
        let s = b.size.max(4.0);
        let above = (0..i).rev().find(|&j| b.baseline - lines[j].baseline > 0.4 * s && lines[j].x0 < b.x1 && lines[j].x1 > b.x0);
        let Some(j) = above else { continue };
        let a = &lines[j];
        let pitch = b.baseline - a.baseline;
        if pitch <= 2.4 * s && (a.size - b.size).abs() <= 1.3 {
            pitches.push(pitch / s);
        }
        let Some(sa) = &shapes[j] else { continue };
        // (Or set centred under it, or against the same right edge.)
        let centred = ((a.x0 + a.x1) - (b.x0 + b.x1)).abs() <= 4.0 && b.x0 > a.x0 + 3.0 && sb.words >= 1;
        let flush = (a.x1 - b.x1).abs() <= 2.0 && b.x0 > a.x0 - 1.0 && (sa.words >= 3 || address_goes_on(a.text.trim(), b.text.trim()));
        let column = (centred || flush) && !ends_statement(&a.text) || sa.hangs.iter().any(|x| (b.x0 - x).abs() <= HANG * s) || (b.x0 - a.x0).abs() <= 3.0 || b.x0 < a.x0 && a.x0 - b.x0 <= 4.0 * s && !sa.labelled;
        // (A passage to complete sets its lines far apart, for the words to
        // write in: a sentence goes on over them.)
        let written = |l: &LayoutLine| GAP_RE.is_match(&l.text);
        if !sb.labelled && !sa.closed && column && (2.4..=4.0).contains(&(pitch / s)) && (a.size - b.size).abs() <= 0.3 && !ends_statement(&a.text) && STARTS_WORD_RE.is_match(b.text.trim()) {
            apart.push((j, i, written(a) && written(b) || boxed(a) || boxed(b)));
        } else if !sb.labelled && !sa.closed && column && (2.4..=4.0).contains(&(pitch / s)) && (a.size - b.size).abs() <= 0.3 && !ends_statement(&a.text) && b.text.trim().starts_with(|c: char| c.is_alphanumeric()) {
            // (In a passage with boxes to fill, a name or a number too: "… los
            // derechos humanos en / Venezuela.")
            apart.push((j, i, false));
        }
        if !sb.labelled && !sa.closed && column && (sa.size - sb.size).abs().min((a.size - b.size).abs()) <= 1.3 && pitch <= if goes_over(a, b) || tall_between(a, b) { 3.0 } else { 2.4 } * s && !counted(i) && !counted(j) && !(MARKS_RE.is_match(&plain_line(&b.text))) {
            pairs.push((j, i));
        }
    }
    // The gap that ends a sentence, alone under it: "… is known as / ……… ."
    static GAP_END_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:[.…]{5,}|_{3,}) ?\.$").unwrap());
    let mut ended: Vec<(usize, usize)> = pairs.iter().copied().filter(|&(j, i)| GAP_END_RE.is_match(lines[i].text.trim()) && lines[j].text.trim().ends_with(|c: char| c.is_alphabetic() || c == ',')).collect();
    // (One passage is set alike throughout: a line with no box in it goes on
    // as its neighbours do.)
    let boxes: Vec<&LayoutLine> = apart.iter().filter(|p| p.2).flat_map(|p| [&lines[p.0], &lines[p.1]]).filter(|l| boxed(l)).collect();
    let passage = |i: usize| boxes.iter().filter(|b| (b.x0 - lines[i].x0).abs() <= 3.0 && (b.size - lines[i].size).abs() <= 0.3).count() >= 3;
    ended.extend(apart.iter().filter(|&&(j, i, fills)| fills || passage(j) && passage(i)).map(|p| (p.0, p.1)));
    // A sentence broken before the gap it ends in, set apart for the words to
    // be written there: "… on a red flower, the red light / is ______ ." (AQA
    // Physics Jun 2024 P1F Q6).
    let to_its_gap = |j: usize, i: usize| {
        let (a, b) = (&lines[j], &lines[i]);
        let gap = GAP_RE.find(&b.text).map(|g| b.text[..g.start()].trim_end());
        gap.is_some_and(|t| LEANS_RE.is_match(t))
            && !GAP_RE.is_match(&a.text)
            && shapes[j].as_ref().is_some_and(|s| s.words >= 4)
            && a.text.trim_end().ends_with(|c: char| c.is_alphabetic() || c == ',')
            && first_letter(b.text.trim()).is_some_and(|c| c.is_lowercase())
            && (b.x0 - a.x0).abs() <= 3.0
            && b.baseline - a.baseline <= 2.6 * b.size.max(4.0)
    };
    ended.extend(pairs.iter().copied().chain(apart.iter().map(|p| (p.0, p.1))).filter(|&(j, i)| to_its_gap(j, i)));
    // An address goes on under the line it is broken in, however short that is.
    ended.extend(pairs.iter().copied().filter(|&(j, i)| address_goes_on(lines[j].text.trim(), lines[i].text.trim())));
    // The note beside a drawing: "Not drawn / accurately", "NOT TO / SCALE".
    static NOTE_START_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:not drawn|not to|diagram(?: accurately| not| not accurately)?)$").unwrap());
    static NOTE_END_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:(?:not )?accurately(?: drawn)?|(?:to )?scale|drawn)$").unwrap());
    let note = |k: usize| plain_line(&lines[k].text).trim().trim_matches(['*', '.']).to_lowercase();
    for i in 0..lines.len() {
        let s = lines[i].size.max(4.0);
        let under = |j: &usize| (0.5 * s..=1.8 * s).contains(&(lines[i].baseline - lines[*j].baseline)) && lines[*j].x0 < lines[i].x1 && lines[*j].x1 > lines[i].x0;
        if NOTE_END_RE.is_match(&note(i)) {
            ended.extend((0..i).rev().find(under).filter(|&j| NOTE_START_RE.is_match(&note(j))).map(|j| (j, i)));
        }
    }
    // The page's text column.
    let wide = shapes.iter().enumerate().filter_map(|(k, c)| c.as_ref().map(|c| (lines[k].x0, c.text_x1)));
    let page = wide.fold((f32::MAX, f32::MIN), |m, (x0, x1)| (m.0.min(x0), m.1.max(x1)));
    // A sentence with a gap in it, broken where its line is full, goes on
    // however far apart its lines are set: "… needed to have the same effect /
    // as the same catalyst made of normal sized particles is ______ ." (AQA
    // Chemistry Jun 2022 P1 Q7).
    let full_before = |j: usize, i: usize| {
        let (a, b) = (&lines[j], &lines[i]);
        let (Some(sa), Some(sb)) = (&shapes[j], &shapes[i]) else { return false };
        (GAP_RE.is_match(&a.text) || GAP_RE.is_match(&b.text))
            && sa.words >= 4
            && a.text.trim_end().ends_with(|c: char| c.is_alphabetic() || c == ',')
            && STARTS_WORD_RE.is_match(b.text.trim())
            && (sb.text_x0 - sa.text_x0).abs() <= 3.0
            && page.1 - sa.text_x1 <= 0.15 * (page.1 - sa.text_x0)
    };
    ended.extend(pairs.iter().copied().chain(apart.iter().map(|p| (p.0, p.1))).filter(|&(j, i)| full_before(j, i)));
    pitches.sort_by(f32::total_cmp);
    let usual = pitches.get(pitches.len() / 4).copied().unwrap_or(1.2);
    // One pitch below, or as close as print allows under a tall formula.
    pairs.retain(|&(j, i)| {
        let (a, b, s) = (&lines[j], &lines[i], lines[i].size.max(4.0));
        let tall = |l: &LayoutLine| l.y1 - l.y0 > 1.5 * s;
        // (Or two, where the sentence can only go on.)
        let goes_on = LEANS_RE.is_match(a.text.trim()) && first_letter(b.text.trim()).is_some_and(|c| c.is_lowercase());
        (b.baseline - a.baseline) / s <= (1.2 * usual).max(if goes_over(a, b) || tall_between(a, b) { 3.0 } else if goes_on { 2.0 } else { 1.45 }) || (tall(a) || tall(b)) && b.y0 - a.y1 <= 0.7 * s
    });
    // The right edge of a line's column: that of the lines it stands among,
    // or of all that start where it does, where they are a column of prose
    // (many reach one edge), and of the page's text otherwise.
    let column = |x: f32, ends: &[f32]| {
        let right = ends.iter().copied().fold(f32::MIN, f32::max);
        let reach = ends.iter().filter(|&&e| right - e <= 0.12 * (right - x)).count();
        (ends.len() >= 5 && reach >= 3 && 2 * reach >= ends.len()).then_some(right)
    };
    let edge = |run: &[usize], i: usize| {
        let x = lines[i].x0;
        let own: Vec<f32> = run.iter().flat_map(|&k| [pairs[k].0, pairs[k].1]).collect::<std::collections::BTreeSet<_>>().iter().filter_map(|&k| shapes[k].as_ref()).map(|c| c.text_x1).collect();
        let same = |k: usize| shapes[k].as_ref().filter(|c| (c.text_x0 - x).abs() <= 4.0 || (lines[k].x0 - x).abs() <= 4.0);
        let ends: Vec<f32> = (0..lines.len()).filter_map(same).map(|c| c.text_x1).collect();
        column(x, &own).or_else(|| column(x, &ends)).unwrap_or(page.1)
    };
    let words = |t: &str| t.split_whitespace().filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2 && !w.contains(['$', '\\'])).count();
    let capital = |k: usize| first_letter(lines[pairs[k].1].text.trim()).is_some_and(|c| c.is_uppercase());
    // Verse opens its lines with capitals, in the middle of a sentence too.
    let verse = |ks: &[usize], least: usize| {
        let open: Vec<usize> = ks.iter().copied().filter(|&k| !ends_statement(&lines[pairs[k].0].text) && !FIGURE_END_RE.is_match(lines[pairs[k].0].text.trim())).collect();
        open.len() >= least && 4 * open.iter().filter(|&&k| capital(k)).count() >= 3 * open.len()
    };
    let worded = |k: usize| shapes[pairs[k].0].as_ref().is_some_and(|a| a.words >= 4) && words(&lines[pairs[k].0].text) >= 3;
    let in_verse = verse(&(0..pairs.len()).filter(|&k| worded(k)).collect::<Vec<_>>(), 4);
    let mut out: BTreeMap<usize, usize> = ended.into_iter().map(|(j, i)| (i, j)).collect();
    let mut runs: Vec<Vec<Break>> = Vec::new();
    // Runs of lines, each under the last: where most stop short, the breaks
    // are the text's own.
    for from in 0..pairs.len() {
        if pairs[..from].iter().any(|p| p.1 == pairs[from].0) {
            continue;
        }
        let mut run = vec![from];
        for k in from + 1..pairs.len() {
            if pairs[k].0 == pairs[run[run.len() - 1]].1 {
                run.push(k);
            }
        }
        // Each break between lines of words: whether it falls where the
        // column ends, and within a sentence.
        let mut breaks: Vec<Break> = Vec::new();
        for &k in &run {
            let (j, i) = pairs[k];
            let (Some(a), Some(b)) = (&shapes[j], &shapes[i]) else { continue };
            let (ta, tb) = (lines[j].text.trim(), lines[i].text.trim());
            if !worded(k) {
                continue;
            }
            let (s, x) = (lines[i].size.max(4.0), lines[i].x0.min(lines[j].x0.max(lines[i].x0 - 4.0 * lines[i].size.max(4.0))));
            let aside = lines[i].x0 > lines[j].x0 + 3.0 && !a.hangs.iter().any(|h| (lines[i].x0 - h).abs() <= HANG * s);
            // (A line set aside from the column is as wide as what it is set by.)
            // (A statement goes as far as the boxes to tick beside it: "There
            // are more green discs than / blue discs.  ☐ ☐ ☐".)
            let boxes = {
                let beside: Vec<_> = pg.paths.iter().filter(|p| p.x0 > a.text_x1.max(b.text_x1) && p.y0 < lines[i].y1 && p.y1 > lines[j].y0).collect();
                let distinct = |mut at: Vec<f32>| {
                    at.sort_by(f32::total_cmp);
                    at.dedup_by(|a, b| (*a - *b).abs() < 5.0);
                    at
                };
                let square = |w: f32, h: f32| (10.0..=60.0).contains(&w) && (w - h).abs() <= 3.0;
                // (Drawn whole, or ruled side by side.)
                let mut at: Vec<f32> = beside.iter().filter(|p| square(p.x1 - p.x0, p.y1 - p.y0)).map(|p| p.x0).collect();
                let sides: Vec<_> = beside.iter().filter(|p| p.x1 - p.x0 <= 1.5 && p.y1 - p.y0 >= 10.0).collect();
                at.extend(sides.iter().filter(|p| sides.iter().any(|o| (o.y0 - p.y0).abs() <= 1.0 && square(o.x0 - p.x0, p.y1 - p.y0))).map(|p| p.x0));
                let at = distinct(at);
                (at.len() >= 2).then(|| at[0])
            };
            let (x, right) = if aside { (lines[j].x0, lines[j].x1.max(lines[i].x1)) } else { (x, edge(&run, i).min(boxes.unwrap_or(f32::MAX))) };
            let share = (a.text_x1 - x) / (right - x).max(1.0);
            // (So does a name set as code among words: "… the attribute /
            // `+success() : Boolean` in the class …".)
            let name = || tb.strip_prefix('`').and_then(|t| t.split_once('`')).is_some_and(|(_, rest)| first_letter(rest.trim_start()).is_some_and(|c| c.is_lowercase()));
            let lower = first_letter(tb).is_some_and(|c| c.is_lowercase()) || name();
            let open = !ends_statement(ta);
            // (A typesetter can end a line a word early.)
            let full = share >= 0.5 && a.text_x1 + 0.2 * s + b.first > right - 1.0;
            // (A quantity stays in one piece, "using / 16 bits as shown", "a
            // flask of volume / 9.40 × 10³ cm³.": no statement of its own, and
            // not a part's label, "10 (a) (i)", nor one of a list of years.)
            let quantity = || {
                let first = tb.split(". ").next().and_then(|s| s.split(": ").next()).unwrap_or(tb);
                let whole = tb.ends_with('.') && a.text_x1 + 0.2 * s + b.text_x1 - b.text_x0 > right - 1.0;
                tb.trim_start_matches('$').starts_with(|c: char| c.is_ascii_digit())
                    && !ta.starts_with(|c: char| c.is_ascii_digit())
                    && !NUMBERED_PART_RE.is_match(tb)
                    && !RELATION_RE.is_match(first)
                    && (share >= 0.85 && words(tb) >= 3 || share >= 0.6 && whole)
            };
            // The tail of a sentence that a capital opens: a name broken in
            // two ("on the Cold / War in the 1950s."), or a noun of German
            // with its verb ("das wichtigste Thema in der / Novelle ist.").
            let tail = || {
                let named = SPLIT_NAME_RE.is_match(ta) && CAPITAL_WORD_RE.is_match(tb) && (ends_statement(tb) || b.text_x1 > right - 4.0 * s);
                let opens = TASK_RE.is_match(tb) || IMPERATIVE_RE.is_match(tb) || GUIDES_RE.is_match(tb) || speaks(tb);
                !in_verse && share >= 0.84 && a.words >= 8 && !opens && !FIGURE_END_RE.is_match(ta) && (named || ends_statement(tb) && !tb.ends_with(':') && b.words <= 4 || tb.starts_with("Sie "))
            };
            // (Under the words of a bullet, not under the bullet: "• … which is
            // intended to allow / StarLight Coffee to store …".)
            let hung = open && ta.starts_with(['•', '●', '▪', '■', '◦', '○']) && a.words >= 5 && share >= 0.6 && lines[i].x0 > lines[j].x0 + 5.0 && (b.text_x0 - a.text_x0).abs() <= 3.0 && (lines[i].baseline - lines[j].baseline) / s <= 1.2 * usual;
            let ends = full || hung || open && (share >= 0.6 && (lower || breaks_at_hyphen(ta, tb)) || quantity() || tail());
            // (A line that ends its sentence a word early.)
            let early = !open && share >= 0.88;
            let leans = share >= 0.6 && (LEANS_RE.is_match(ta) || PLACE_RE.is_match(ta) && tb.starts_with(|c: char| c.is_ascii_digit()));
            breaks.push(Break { pair: k, ends, open, leans, early });
        }
        let open: Vec<bool> = breaks.iter().filter(|b| b.open).map(|b| b.ends).collect();
        let kept = open.iter().filter(|&&ends| ends).count();
        // (German prose, thick with capitals, still fills its lines.)
        let capitals = breaks.iter().filter(|b| b.open && capital(b.pair)).count();
        // (A line of prose is longer than one of verse.)
        let short = breaks.iter().filter(|b| b.open).any(|b| lines[pairs[b.pair].0].text.trim().chars().count() < 64);
        let of_verse = verse(&breaks.iter().map(|b| b.pair).collect::<Vec<_>>(), 3) && 4 * kept < 3 * open.len() || in_verse && short && 2 * capitals > open.len() && (open.len() < 4 || 4 * kept < 3 * open.len());
        if of_verse {
            continue;
        }
        // (Among short lines, "Pair 1 … / Pair 2 …", a sentence that breaks on
        // a word that leans on the next still goes on.)
        if open.len() >= 3 && 2 * kept < open.len() {
            breaks.retain(|b| b.ends && b.open && b.leans && !capital(b.pair));
        }
        runs.push(breaks);
    }
    // (Where a text's lines start, and their size.)
    let set = |run: &[Break]| run.first().map(|b| &lines[pairs[b.pair].1]).map(|l| (l.x0, l.size));
    let alike = |a: Option<(f32, f32)>, b: Option<(f32, f32)>| matches!((a, b), (Some(a), Some(b)) if (a.0 - b.0).abs() <= 4.0 && (a.1 - b.1).abs() <= 0.3);
    for breaks in &runs {
        let share = |runs: &mut dyn Iterator<Item = &Vec<Break>>| {
            let open: Vec<bool> = runs.flatten().filter(|b| b.open).map(|b| b.ends).collect();
            open.len() >= 4 && 4 * open.iter().filter(|&&ends| ends).count() >= 3 * open.len()
        };
        // Running prose: a passage, whose sentences end where they end.
        let passage = share(&mut std::iter::once(breaks));
        // Or a text in paragraphs set apart from each other: within one of
        // them a new line is never a new paragraph.
        let like: Vec<&Vec<Break>> = runs.iter().filter(|r| alike(set(r), set(breaks))).collect();
        let spaced = like.len() >= 2 && share(&mut like.iter().copied());
        // Or one paragraph, each of its lines as full as they get.
        let solid = breaks.len() >= 3 && breaks.iter().any(|b| b.open) && breaks.iter().all(|b| b.ends);
        for &Break { pair: k, ends, open, leans, early } in breaks {
            let (j, i) = pairs[k];
            let (Some(a), Some(b)) = (&shapes[j], &shapes[i]) else { continue };
            let (ta, tb) = (lines[j].text.trim(), lines[i].text.trim());
            let lower = first_letter(tb).is_some_and(|c| c.is_lowercase());
            // A heading, a caption or a speaker's name starts a text of its
            // own; so does a capital after a figure or a gap to write in.
            // One formula after another is a line of its own too.
            let lead = a.heading || b.heading || !open;
            // (Not where one is a quantity's unit: "0.100 mol dm⁻³ / CH₃COONa".)
            let formulas = ta.ends_with('$') && tb.starts_with('$') && [ta.trim_end_matches('$').rsplit('$').next(), tb[1..].split('$').next()].iter().flatten().any(|f| RELATION_RE.is_match(f));
            // (Within a passage a sentence may start as an instruction does,
            // "Where local governments could …", under a line that is full.)
            // (Set as close as the lines of one paragraph.)
            let close = (lines[i].baseline - lines[j].baseline) / lines[i].size.max(4.0) <= (1.2 * usual).max(1.45);
            let filled = !open && (ends && passage || close && (spaced || solid) && !IMPERATIVE_RE.is_match(tb) && (ends || early && !GUIDES_RE.is_match(tb)));
            // (A note in brackets that closes the sentence, or its last word in
            // bold: "la casilla correcta / **(A–C)**.", "the structure labelled
            // / **A**.")
            let noted = open && ends && (NOTE_RE.is_match(tb) || b.words <= 2 && tb.trim_end_matches('*').ends_with('.') && a.words >= 4);
            let own = a.bold[1] != b.bold[0] && lead && !(open && (lower || noted || LEANS_RE.is_match(ta))) || ta.ends_with(':') && !goes_through(tb) || formulas || speaks(tb) || capital(k) && (FIGURE_END_RE.is_match(ta) || TASK_RE.is_match(tb) && !LEANS_RE.is_match(ta) && !filled) || DEFINES_RE.is_match(ta) && DEFINES_RE.is_match(tb);
            // (Lines set centred each stand alone unless the sentence goes on.)
            let aside = lines[i].x0 > lines[j].x0 + 3.0 && !a.hangs.iter().any(|h| (lines[i].x0 - h).abs() <= HANG * lines[i].size.max(4.0));
            if (ends || leans || filled) && !own && (open || passage || filled || ta.ends_with(':')) && (!aside || lower || LEANS_RE.is_match(ta) || ta.contains("://") || tb.contains("://")) {
                out.insert(i, j);
            }
        }
    }
    out
}

/// A few words in brackets and the stop after them.
static NOTE_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\**\([^()]{1,24}\)\**\.\**$").unwrap());

/// A break between two lines.
struct Break {
    /// The place of the two lines among the page's pairs.
    pair: usize,
    /// It falls where the column ends.
    ends: bool,
    /// It falls within a sentence.
    open: bool,
    /// The line above ends on a word that leans on the next.
    leans: bool,
    /// That line ends its sentence a word early.
    early: bool,
}

/// A line that ends within a name, and one that starts with a capital.
static SPLIT_NAME_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[a-z,]\**\s+\**\p{Lu}[\p{Ll}’'-]+\**$").unwrap());
static CAPITAL_WORD_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\**\p{Lu}[\p{Ll}’'-]+\b").unwrap());

/// A part under its question's number: "10 (a) (i) Find the value of a".
static NUMBERED_PART_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\d{1,2} ?\([a-z]{1,4}\)").unwrap());

/// How far a line may start from where the text above it does, in ems: a
/// bracket's ink starts later than a letter's.
const HANG: f32 = 0.38;

/// Whether what follows a colon is more of the sentence rather than a list:
/// it ends within the line, and another begins.
fn goes_through(next: &str) -> bool {
    static THROUGH_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[a-z][^.;]{8,}\. [A-Z][a-z]* [a-z]").unwrap());
    THROUGH_RE.is_match(next)
}

/// The opening of an instruction or a new statement, for a line above it that
/// ends without a stop.
static TASK_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^\**(?:Use|Using|Find|Work|Calculate|Determine|Show|Prove|Give|Explain|Describe|State|Write|Draw|Plot|Complete|Tick|Circle|What|Which|How|Why|Who|When|Where|You|Your|The|There|This|These|It|In|If|Hence|He|She|They|Here)\b").unwrap()
});

/// An instruction or a question: a line of its own in a question's text.
static IMPERATIVE_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^\**(?:Use|Using|Find|Work|Calculate|Determine|Show|Prove|Give|Explain|Describe|State|Write|Draw|Plot|Complete|Tick|Circle|Name|Identify|Suggest|Discuss|Evaluate|Assess|Analyse|Compare|Outline|Define|Justify|Choose|Answer|Read|Study|Refer|Look|What|Which|How|Why|Who|You should|Your)\b").unwrap()
});

/// The opening of advice on a task, which can run on in its paragraph where
/// the line above is full ("You must relate your discussion to …").
static GUIDES_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^\**(?:You (?:must|may|can|will)|Assume|Include|Make|Add|Label|List|Sketch|Estimate|Predict|Consider|Support|To what|Justifiez|Donnez|Décrivez|Expliquez|Écrivez|Répondez)\b").unwrap()
});

/// A line that ends on a word its sentence cannot end on.
static LEANS_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?:\b(?:a|an|the|of|in|on|to|at|by|for|from|with|and|or|is|are|was|were|that|as|between|into|about|than|least|most|over|under|not|which|who|whose|must|can|will|would|should|could|may|might|has|have|had|its|their|his|her|our|your|this|these|those|each|every|any|some|no|if|when|where|while|because|so|but|play|novel|film|text)|,)\**$").unwrap());

/// A line that ends on a word that a number follows: "above / 60° north".
static PLACE_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\b(?:above|below|near|after|before|during|under|around|approximately|nearly|almost|per|until|since|exactly|only)$").unwrap());

/// The sign of a statement in a formula.
static RELATION_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[=<>:]|\\(?:equiv|le|ge|leqslant|geqslant|approx|neq?|propto|in|sim)\b").unwrap());

/// An entry of a list of what letters stand for: "V = volume of sphere".
pub(crate) static DEFINES_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\S+(?: \S+)?\s*=").unwrap());

/// The end of a line that closes with a figure, a formula or a gap to write
/// in: a sentence may end there unmarked.
static FIGURE_END_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?:[\d$)]|\.{4,}|_{3,}|…)\**$").unwrap());

/// A web address broken at the end of a line goes on with no space.
pub(crate) fn runs_tight(line: &str, next: &str) -> bool {
    breaks_at_hyphen(line, next) || address_goes_on(line, next)
}

fn address_goes_on(line: &str, next: &str) -> bool {
    // (A capital opens the next sentence, or the next address: "Text B:
    // https://…" under "Text A: https://…/". One in an address has more of it
    // behind.)
    let first = next.split_whitespace().next().unwrap_or("");
    let piece = first.contains(['/', '-', '_', '%', '=', '&']) || first.contains(|c: char| c.is_ascii_digit());
    let opens = |w: &str| first.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c.is_ascii_uppercase() && piece && !w.ends_with(['.', '?']));
    // (Its middle, on a line between two breaks.
    // A line to write on is none.)
    let middle = |w: &str| w.chars().filter(|c| c.is_ascii_alphanumeric()).count() >= 20 && w.matches(['/', '-', '_', '=']).count() >= 4;
    let broken = |w: &str| (w.contains("://") || w.contains("www.") || middle(w)) && w.ends_with(['/', '_', '-', '.', '=', '?', '&']) && opens(w);
    line.split_whitespace().next_back().is_some_and(broken)
}

/// A line of dialogue: "TOM: …", "Speaker B: …".
fn speaks(t: &str) -> bool {
    static SPEAKER_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\**[A-Z][\w.’' ]{0,24}:\**(?:\s|$)").unwrap());
    SPEAKER_RE.is_match(t)
}

/// Whether the first line of a page or column goes on with the last one of
/// the page or column before.
pub(crate) fn runs_over(a: &LayoutLine, b: &LayoutLine) -> bool {
    let (ta, tb) = (a.text.trim(), b.text.trim());
    let prose = |l: &LayoutLine| !l.code && !l.text.contains(['\t', '|', '\u{FFFC}', '│']) && l.text.split_whitespace().count() >= 5;
    prose(a) && !b.code && !tb.contains(['|', '\u{FFFC}', '│']) && (a.size - b.size).abs() <= 0.5 && !ends_statement(ta) && !ta.ends_with([']', ';']) && first_letter(tb).is_some_and(|c| c.is_lowercase()) && !tb.starts_with('(') && !tb.split_whitespace().next().is_some_and(|w| w.len() <= 4 && w.ends_with([')', '.']))
}
