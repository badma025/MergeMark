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

static MARKS_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\**[\[(](?:Total\s*[:=]?\s*)?\d{1,3}(?:\s*\+\s*\d{1,3})*(?:\s*marks?)?[\])]\**$").unwrap());

fn shape(pg: &PageGlyphs, line: &LayoutLine) -> Option<Shape> {
    static LABEL_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:(?:\(?[a-z]{1,4}\)|\(?\d{1,2}[.)]\)?|\([A-Z]\))\*?|\d{1,2}\*|[•●▪■◦○▸►✓✗*]|[–−-])$").unwrap());
    static LETTER_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:[A-Z][.)]?|\d{1,2}|\.|[a-z][.)]|[ivx]{1,4}[.)]?)$").unwrap());
    let t = line.text.trim();
    // (A line of code by its own, not one that opens with a name.)
    let listing = t.starts_with('`') && t.split('`').step_by(2).flat_map(str::split_whitespace).all(|w| !w.contains(char::is_alphanumeric));
    if line.code || t.is_empty() || listing || t.starts_with('|') || t.contains(['\u{FFFC}', '│']) {
        return None;
    }
    let mut cells: Vec<&str> = t.split('\t').map(str::trim).filter(|c| !c.is_empty()).collect();
    let closed = cells.last().is_some_and(|c| MARKS_RE.is_match(&plain_line(c)));
    if closed {
        cells.pop();
    }
    // (A label set off in a column of its own: "0 6 . 3", "(b)".)
    static LEAD_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\**(?:[\d .]{1,9}|(?:Either|Or|EITHER|OR)|(?:\d{1,2}\s*)?(?:\(?[a-z]{1,4}\)\s*)+|[A-Z]|[•●▪■◦○▸►–−-])\**$").unwrap());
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
        if !(choice || LABEL_RE.is_match(&words[start].0) || gap > 0.55 * s && LETTER_RE.is_match(&words[start].0)) {
            break;
        }
        start += 1;
    }
    let body = words.get(start..end).filter(|b| !b.is_empty())?;
    let bold = [glyphs.iter().find(|g| g.ch.is_alphanumeric()), glyphs.iter().rev().find(|g| g.ch.is_alphanumeric())].map(|g| g.is_some_and(|g| g.bold));
    let heading = glyphs.iter().filter(|g| g.x0 >= body[0].1 - 0.5 && g.ch.is_alphanumeric()).all(|g| g.bold);
    let hangs = (1..body.len().min(5)).filter(|&k| body[k].1 - body[k - 1].2 > 0.4 * s).map(|k| body[k].1).chain([body[0].1]).collect();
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
    // The usual pitch of the page's lines.
    let mut pitches: Vec<f32> = Vec::new();
    // Each line and the one it stands under.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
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
        let flush = (a.x1 - b.x1).abs() <= 2.0 && b.x0 > a.x0 - 1.0 && sa.words >= 3;
        let column = (centred || flush) && !ends_statement(&a.text) || sa.hangs.iter().any(|x| (b.x0 - x).abs() <= HANG * s) || (b.x0 - a.x0).abs() <= 3.0 || b.x0 < a.x0 && a.x0 - b.x0 <= 4.0 * s && !sa.labelled;
        if !sb.labelled && !sa.closed && column && (sa.size - sb.size).abs().min((a.size - b.size).abs()) <= 1.3 && pitch <= 2.4 * s && !counted(i) && !counted(j) && !(MARKS_RE.is_match(&plain_line(&b.text))) {
            pairs.push((j, i));
        }
    }
    pitches.sort_by(f32::total_cmp);
    let usual = pitches.get(pitches.len() / 4).copied().unwrap_or(1.2);
    // One pitch below, or as close as print allows under a tall formula.
    pairs.retain(|&(j, i)| {
        let (a, b, s) = (&lines[j], &lines[i], lines[i].size.max(4.0));
        let tall = |l: &LayoutLine| l.y1 - l.y0 > 1.5 * s;
        // (Or two, where the sentence can only go on.)
        let goes_on = LEANS_RE.is_match(a.text.trim()) && first_letter(b.text.trim()).is_some_and(|c| c.is_lowercase());
        (b.baseline - a.baseline) / s <= (1.2 * usual).max(if goes_on { 2.0 } else { 1.45 }) || (tall(a) || tall(b)) && b.y0 - a.y1 <= 0.7 * s
    });
    // The page's text column.
    let wide = shapes.iter().enumerate().filter_map(|(k, c)| c.as_ref().map(|c| (lines[k].x0, c.text_x1)));
    let page = wide.fold((f32::MAX, f32::MIN), |m, (x0, x1)| (m.0.min(x0), m.1.max(x1)));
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
    let mut out = BTreeMap::new();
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
        let mut breaks: Vec<(usize, bool, bool, bool)> = Vec::new();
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
            let (x, right) = if aside { (lines[j].x0, lines[j].x1.max(lines[i].x1)) } else { (x, edge(&run, i)) };
            let share = (a.text_x1 - x) / (right - x).max(1.0);
            let lower = first_letter(tb).is_some_and(|c| c.is_lowercase());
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
            let ends = full || open && (share >= 0.6 && (lower || breaks_at_hyphen(ta, tb)) || quantity());
            let leans = share >= 0.6 && (LEANS_RE.is_match(ta) || PLACE_RE.is_match(ta) && tb.starts_with(|c: char| c.is_ascii_digit()));
            breaks.push((k, ends, open, leans));
        }
        let open: Vec<bool> = breaks.iter().filter(|b| b.2).map(|b| b.1).collect();
        let kept = open.iter().filter(|&&ends| ends).count();
        // (German prose, thick with capitals, still fills its lines.)
        let capitals = breaks.iter().filter(|b| b.2 && capital(b.0)).count();
        // (A line of prose is longer than one of verse.)
        let short = breaks.iter().filter(|b| b.2).any(|b| lines[pairs[b.0].0].text.trim().chars().count() < 64);
        let of_verse = verse(&breaks.iter().map(|b| b.0).collect::<Vec<_>>(), 3) && 4 * kept < 3 * open.len() || in_verse && short && 2 * capitals > open.len() && (open.len() < 4 || 4 * kept < 3 * open.len());
        if of_verse || open.len() >= 3 && 2 * kept < open.len() {
            continue;
        }
        // Running prose: a passage, whose sentences end where they end.
        let passage = open.len() >= 4 && 4 * kept >= 3 * open.len();
        for &(k, ends, open, leans) in &breaks {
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
            let own = a.bold[1] != b.bold[0] && lead && !(open && lower) || ta.ends_with(':') && !goes_through(tb) || formulas || speaks(tb) || capital(k) && (FIGURE_END_RE.is_match(ta) || TASK_RE.is_match(tb) && !LEANS_RE.is_match(ta)) || DEFINES_RE.is_match(ta) && DEFINES_RE.is_match(tb);
            // (Lines set centred each stand alone unless the sentence goes on.)
            let aside = lines[i].x0 > lines[j].x0 + 3.0 && !a.hangs.iter().any(|h| (lines[i].x0 - h).abs() <= HANG * lines[i].size.max(4.0));
            if (ends || leans) && !own && (open || passage || ta.ends_with(':')) && (!aside || lower || LEANS_RE.is_match(ta) || ta.contains("://") || tb.contains("://")) {
                out.insert(i, j);
            }
        }
    }
    out
}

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

/// A line that ends on a word its sentence cannot end on.
static LEANS_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?:\b(?:a|an|the|of|in|on|to|at|by|for|from|with|and|or|is|are|was|were|that|as|between|into|about|than|least|most|over|under|not|which|who|whose|must|can|will|would|should|could|may|might|has|have|had|its|their|his|her|our|your|this|these|those|each|every|any|some|no|if|when|where|while|because|so|but|play|novel|film|text)|,)\**$").unwrap());

/// A line that ends on a word that a number follows: "above / 60° north".
static PLACE_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\b(?:above|below|near|after|before|during|under|around|approximately|nearly|almost|per|until|since|exactly|only)$").unwrap());

/// The sign of a statement in a formula.
static RELATION_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[=<>:]|\\(?:equiv|le|ge|leqslant|geqslant|approx|neq?|propto|in|sim)\b").unwrap());

/// An entry of a list of what letters stand for: "V = volume of sphere".
static DEFINES_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\S+(?: \S+)?\s*=").unwrap());

/// The end of a line that closes with a figure, a formula or a gap to write
/// in: a sentence may end there unmarked.
static FIGURE_END_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?:[\d$)]|\.{4,}|_{3,}|…)\**$").unwrap());

/// A web address broken at the end of a line goes on with no space.
pub(crate) fn runs_tight(line: &str, next: &str) -> bool {
    // (An address at the end of a sentence: the next one opens in a capital.)
    let opens = |w: &str| next.trim_start().starts_with(|c: char| if w.ends_with(['.', '?']) { c.is_ascii_lowercase() || c.is_ascii_digit() } else { c.is_ascii_alphanumeric() });
    let broken = |w: &str| (w.contains("://") || w.contains("www.")) && w.ends_with(['/', '_', '-', '.', '=', '?', '&']) && opens(w);
    breaks_at_hyphen(line, next) || line.split_whitespace().next_back().is_some_and(broken)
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
