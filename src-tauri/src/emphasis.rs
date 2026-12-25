//! Bold and italics that carry meaning, put back on a finished card.
//!
//! A paper prints "not", a defined term or a book's title in bold or italics
//! within a sentence; a card's text is read, checked and flagged without
//! them. Its very last step marks those words again: the words of the
//! question's lines, each with its type, are matched with the card's words in
//! order, and markers are set round the ones that differ in type from the
//! rest of their paragraph. A paragraph all in one type (an instruction, a
//! subheading, a note) keeps it where most of the question is set in another;
//! a question's own heading, or one all in bold, stays plain. Nothing but
//! markers is added, so a card's words, numbers and marks cannot change.

use crate::layout::{is_space_char, plain_line, LayoutLine, LayoutPage, LayoutQuestion, PageGlyphs};
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

/// A letter or digit of a line, with its type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letter {
    ch: char,
    bold: bool,
    italic: bool,
    /// It starts a word.
    starts: bool,
}

/// What a text is matched by: its letters and digits.
fn key(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase)
}

/// Whether a line, more than a letter or two, is in bold throughout.
pub(crate) fn in_bold(letters: &[Letter]) -> bool {
    letters.len() >= 4 && letters.iter().all(|c| c.bold)
}

/// The letters of each of a page's lines, code aside: a table's cell by cell.
pub(crate) fn typed_letters(pg: &PageGlyphs, lines: &[LayoutLine]) -> BTreeMap<usize, Vec<Letter>> {
    let mut out = BTreeMap::new();
    for (i, line) in lines.iter().enumerate() {
        if line.code || line.glyphs.is_empty() {
            continue;
        }
        let table = is_table(&line.text);
        let mut glyphs: Vec<_> = line.glyphs.iter().map(|&g| &pg.glyphs[g]).filter(|g| g.angle.abs() < 1.0).collect();
        // (A line made of more than one keeps its letters in the order it
        // reads: two captions side by side, each on two lines.)
        let read: String = glyphs.iter().filter(|g| !is_space_char(g.ch)).flat_map(|g| key(g.ch.encode_utf8(&mut [0; 4])).collect::<Vec<_>>()).collect();
        let kept = !table && !read.is_empty() && read == key(&plain_line(&line.text)).collect::<String>();
        if !table && !kept {
            glyphs.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        }
        if line.text.contains('\n') && !table && !kept {
            // (Options set side by side, say: row by row.)
            let mut rows: Vec<f32> = glyphs.iter().map(|g| g.oy).collect();
            rows.sort_by(f32::total_cmp);
            rows.dedup_by(|b, a| *b - *a < 0.6 * line.size.max(4.0));
            glyphs.sort_by_key(|g| rows.partition_point(|&row| row <= g.oy));
        }
        let mut letters = Vec::with_capacity(glyphs.len());
        let (mut last, mut starts) = (f32::MIN, true);
        for g in glyphs {
            if is_space_char(g.ch) {
                starts = true;
                continue;
            }
            // (A gap, or the start of a cell's next line.)
            starts |= g.lx0 - last > 0.14 * line.size.max(4.0) || (table || kept) && last - g.lx1 > line.size.max(4.0);
            last = if table || kept { g.lx1 } else { last.max(g.lx1) };
            for ch in key(g.ch.encode_utf8(&mut [0; 4])) {
                letters.push(Letter { ch, bold: g.bold, italic: g.italic, starts });
                starts = false;
            }
        }
        out.insert(i, letters);
    }
    out
}

fn is_table(text: &str) -> bool {
    text.trim_start().starts_with('|') || text.contains("\n|")
}

/// Where the words of a text start, and its end.
fn word_starts(letters: &[Letter]) -> Vec<usize> {
    (0..letters.len()).filter(|&i| i == 0 || letters[i].starts).chain([letters.len()]).collect()
}

/// The letters of a question's lines in the order its card gives them, with
/// the type of the words that stand out from their paragraph.
pub(crate) fn question_letters(pages: &[LayoutPage], q: &LayoutQuestion) -> Vec<Letter> {
    // (A capital alone is a label where it opens the line: "(iii) X and Y".)
    static LABEL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\**(?:[A-Z]\**\s+)?(?:\(?(?:\d{1,3}(?:\.\d)?|[a-z]|[ivx]{1,5})[).]?\**\s+|\(?[A-Z][).]\**\s+|[\u{2022}\u{25CF}\u{25AA}\u{25A0}\u{25E6}\u{25CB}]\s*|\*\*?)*").unwrap());
    static TAG_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\[(]\s*(?:total\s*(?:for[^\])]*)?[:=]?\s*)?\d{1,3}\s*(?:marks?)?\s*[\])]\**\s*$").unwrap());
    static COUNT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\**\d{1,3}\s+[a-z]").unwrap());
    // The headings a paper's style sets in bold: a caption, a total, a rubric.
    // (Not that of a source, which says where one ends and the next begins.)
    static HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\W*(?:(?:fig(?:ure|\.)?|table|diagram|image|photo\w*|graph|chart|map|task|experiment|section|question|part|step|total|answer|turn\s+over|tableau|tabelle)\b.{0,16}$|\(?total\b|(?:either|or|and)\W*$|(?:section|figure|table)\s+\w+(?:\.\d+)?\s*[:\u{2013}\u{2014}-]|end\s+of|answer\s+(?:all|any|one|two|three|both|either)\b)").unwrap()
    });
    static TURN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\**[A-Z]\d?:\**\t").unwrap());
    // The paragraphs: a line with those that run on from it.
    let mut paragraphs: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut lines = q.lines.clone();
    if let (Some(at), Some(from)) = (crate::layout::sources_first(pages, q), q.reference_from) {
        lines[at..].rotate_left(from - at);
    }
    for &(p, l) in &lines {
        let above = paragraphs.last().and_then(|a| a.last()).copied();
        match (above, paragraphs.last_mut()) {
            (Some((ap, al)), Some(paragraph)) if ap == p && pages[p].flow.get(&l) == Some(&al) => paragraph.push((p, l)),
            _ => paragraphs.push(vec![(p, l)]),
        }
    }
    let mut out: Vec<Letter> = Vec::new();
    // The names of a play's speakers: those that stand alone on their line,
    // and whether one stands before its speech.
    let (mut alone, mut before) = (Vec::new(), false);
    let name = |t: &str| {
        let mut words = t.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()));
        t.split_whitespace().count() <= 3 && words.clone().any(|w| w.chars().count() >= 3) && words.all(|w| w.chars().count() >= 2 && w.chars().all(char::is_uppercase))
    };
    // The paragraphs all in one type, and whether that is bold.
    let mut whole: Vec<((usize, usize), bool)> = Vec::new();
    // (Where the question's own text begins, after what is printed over it.)
    let mut own_from = 0;
    for paragraph in paragraphs {
        if q.lines.get(q.opening).is_some_and(|x| paragraph.contains(x)) {
            own_from = out.len();
        }
        let plain: Vec<String> = paragraph.iter().map(|&(p, l)| plain_line(&pages[p].lines[l].text)).collect();
        let plain = plain.join(" ");
        let mut letters: Vec<Letter> = paragraph.iter().filter_map(|(p, l)| pages[*p].typed.get(l)).flatten().copied().collect();
        // Its text, without the labels before it and the allocation after.
        let labels = LABEL_RE.find(&plain).map_or(0, |m| key(m.as_str()).count());
        let mut labels = if labels >= letters.len() { 0 } else { labels };
        // (The card leaves out its question's number, which a short title
        // before it would be lost with: "Heroes", then "2 3".)
        if q.lines.get(q.opening) == paragraph.first() {
            let digits: String = letters.iter().map(|c| c.ch).take_while(char::is_ascii_digit).collect();
            let number = q.number.to_string();
            let n = [format!("0{number}"), number].iter().find(|n| digits.starts_with(n.as_str())).map_or(0, String::len);
            if n > 0 && n <= labels && n < letters.len() {
                letters.drain(..n);
                labels -= n;
            }
        }
        // ("T for a true statement", "T. S. Eliot": a letter of the text. The
        // letters of a list of options are known by their order; see `apply`.)
        let named = plain.trim_start_matches('*').starts_with(|c: char| c.is_ascii_uppercase()) || !out.is_empty() && COUNT_RE.is_match(&plain);
        let end = letters.len().saturating_sub(TAG_RE.find(&plain).map_or(0, |m| key(m.as_str()).count())).max(labels);
        // (A maths letter's italics are its own.)
        let text = &letters[labels..end];
        let starts = word_starts(text);
        let words: Vec<&[Letter]> = starts.windows(2).map(|w| &text[w[0]..w[1]]).collect();
        let read = |w: &[Letter]| w.iter().filter(|c| c.ch.is_alphabetic()).count() >= 2;
        let all = |f: fn(&Letter) -> bool| words.iter().filter(|w| read(w)).all(|w| w.iter().all(f));
        // (Who speaks is in bold before each of their turns, however little of
        // one is stressed: "S: = **baklava** =".)
        let turn = TURN_RE.is_match(&plain);
        let (all_bold, all_italic) = (all(|c| c.bold) && !turn, all(|c| c.italic));
        let printed = plain.replace('*', "");
        let printed = printed.trim();
        let prose = words.iter().any(|w| w.iter().filter(|c| c.ch.is_alphabetic()).count() >= 3) && !printed.contains(['\t', '\\', '=']);
        let prose = prose && !is_table(&plain);
        let own = (out.len() + if named { 0 } else { labels }, out.len() + end);
        // (A title printed ahead of the question's number is no heading of its own.)
        let ahead = q.lines.iter().take(q.opening).any(|x| *x == paragraph[0]);
        // (Nor is one after it: "5 The United States airline industry" over
        // the extracts, where the text under it is not bold.)
        let title = out.is_empty() && printed.split_whitespace().count() <= 12 && !printed.ends_with(['?', ',', ';']);
        if prose && all_bold && (!out.is_empty() || ahead || title || printed.ends_with(['.', ':'])) && !HEADING_RE.is_match(printed) && !name(printed) {
            whole.push((own, true));
        }
        if prose && all_italic {
            whole.push((own, false));
        }
        if all_bold && name(printed) {
            alone.push((out.len(), out.len() + letters.len()));
        } else if !all_bold && labels == 0 {
            let bold = words.iter().take_while(|w| w.iter().all(|c| c.bold)).count();
            before |= bold > 0 && name(&printed.split_whitespace().take(bold).collect::<Vec<_>>().join(" "));
        }
        for (i, c) in letters.iter_mut().enumerate() {
            let within = i >= if named { 0 } else { labels } && i < end;
            c.bold &= within && !all_bold;
            c.italic &= within && !all_italic;
        }
        out.extend(letters);
    }
    if before || alone.len() >= 3 {
        for (a, b) in alone {
            out[a..b].iter_mut().for_each(|c| c.bold = true);
        }
    }
    // An instruction, a subheading of a text or a note in a type of its own
    // keeps it, unless that is the type of most of the question. (The
    // instructions printed over a question are bold where the question is not.)
    for style in [true, false] {
        let of = || whole.iter().filter(|w| w.1 == style).map(|w| w.0);
        let most = |from: usize| 2 * of().map(|(a, b)| b.max(from) - a.max(from)).sum::<usize>() >= out.len() - from;
        if !most(0) || own_from < out.len() && !most(own_from) {
            for (a, b) in of() {
                out[a..b].iter_mut().for_each(|c| if style { c.bold = true } else { c.italic = true });
            }
        }
    }
    if out.iter().any(|c| c.bold || c.italic) { out } else { Vec::new() }
}

/// A piece of a card's text between spaces.
struct Token {
    /// Its bytes in the card.
    at: std::ops::Range<usize>,
    key: String,
    /// It is part of a line that takes no markers (an allocation, a picture,
    /// a listing, a text with asterisks of its own), or is code.
    fixed: bool,
    /// The cell of a table's row it stands in.
    cell: Option<usize>,
    /// It is a formula, or holds one.
    maths: bool,
    line: usize,
}

fn tokens(content: &str) -> Vec<Token> {
    static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</?[A-Za-z]").unwrap());
    static COMMAND_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\[A-Za-z]+|\\.").unwrap());
    let mut out = Vec::new();
    let (mut at, mut fenced) = (0, false);
    for (n, line) in content.split('\n').enumerate() {
        let t = line.trim_start();
        let fence = t.starts_with("```");
        let fixed = fence || fenced || t.starts_with('#') || line.replace("\\*", "").contains('*') || TAG_RE.is_match(line) || line.contains("](") || line.contains("$$");
        fenced ^= fence;
        // (A formula is one piece, its spaces included, and so is code.)
        let (mut start, mut dollars, mut ticks) = (None, 0usize, 0usize);
        let mut cell = t.starts_with('|').then_some(0);
        for (i, c) in line.char_indices().chain([(line.len(), ' ')]) {
            let escaped = line[..i].ends_with('\\');
            ticks += usize::from(c == '`');
            dollars += usize::from(c == '$' && !escaped && ticks % 2 == 0);
            if c.is_whitespace() && (dollars % 2 == 0 && ticks % 2 == 0 || i == line.len()) {
                if let Some(s) = start.take() {
                    let piece = &line[s..i];
                    let maths = piece.replace("\\$", "").contains('$');
                    let fixed = fixed || piece.contains('`') || piece.bytes().all(|b| b == b'|');
                    cell = cell.map(|c| c + if piece.bytes().all(|b| b == b'|') { piece.len() } else { 0 });
                    out.push(Token { at: at + s..at + i, key: key(&COMMAND_RE.replace_all(piece, "")).collect(), fixed, cell, maths, line: n });
                }
            } else if start.is_none() {
                start = Some(i);
            }
        }
        at += line.len() + 1;
    }
    out
}

/// For each letter of the paper, the letter of the card it stands for: both
/// in reading order. `starts` are the card's letters that start a word.
fn matched(paper: &[Letter], card: &[char], starts: &[bool]) -> Vec<Option<usize>> {
    /// How many letters must agree, from a word's start in both, for the two
    /// to go on together after a text that only one of them has.
    const AGREE: usize = 12;
    let mut places: HashMap<&[char], Vec<usize>> = HashMap::new();
    for j in (0..card.len()).filter(|&j| starts[j]) {
        if let Some(text) = card.get(j..j + AGREE) {
            places.entry(text).or_default().push(j);
        }
    }
    let read: Vec<char> = paper.iter().map(|c| c.ch).collect();
    let mut out = vec![None; paper.len()];
    let (mut i, mut j) = (0, 0);
    // (Neither starts in step with the other, but for a title of a word or two
    // before the question's number, which only the paper has: "Macbeth".)
    let first = (1..card.len().min(read.len())).find(|&n| starts[n] || paper[n].starts);
    let mut together = first.is_some_and(|n| n >= 4 && starts[n] && paper[n].starts && read[..n] == card[..n]);
    let mut resumed = None;
    while i < read.len() && j < card.len() {
        if together && read[i] == card[j] {
            out[i] = Some(j);
            (i, j) = (i + 1, j + 1);
            continue;
        }
        // (A word that was the same only so far is neither's.)
        let back = (0..=i).rev().find(|&a| paper[a].starts).zip((0..=j).rev().find(|&b| starts[b]));
        if let Some((a, b)) = back.filter(|&at| together && Some(at) != resumed && i - at.0 < AGREE && j - at.1 < AGREE) {
            out[a..i].fill(None);
            (i, j) = (a, b);
        }
        // The nearest place, by the letters left out of either.
        let mut next: Option<(usize, usize, usize)> = None;
        for a in (i..read.len()).filter(|&a| paper[a].starts) {
            if next.is_some_and(|(sum, ..)| a - i >= sum) {
                break;
            }
            let place = match read.get(a..a + AGREE) {
                Some(text) => places.get(text).and_then(|p| p.get(p.partition_point(|&b| b < j)).copied()),
                // (The paper's last words: they end the card.)
                None => Some(card.len().saturating_sub(read.len() - a)).filter(|&b| b >= j && starts[b] && card[b..] == read[a..]),
            };
            if let Some(b) = place {
                let sum = a - i + b - j;
                if next.is_none_or(|n| sum < n.0) {
                    next = Some((sum, a, b));
                }
            }
        }
        let Some((_, a, b)) = next else { break };
        (i, j, together, resumed) = (a, b, true, Some((a, b)));
    }
    out
}

/// A star the paper prints ("*Guilt is a key theme", "*5 of this question's
/// marks") written as one: alone on its line it is no marker, and none can be
/// set in the line beside it.
fn escape_lone_stars(content: &str) -> String {
    let mut fenced = false;
    let lines = content.split('\n').map(|line| {
        let fence = line.trim_start().starts_with("```");
        let code = fenced || fence;
        fenced ^= fence;
        let mut stars = line.match_indices('*');
        match (stars.next(), stars.next()) {
            (Some((at, _)), None) if !code && !line.contains(['$', '`', '|']) && !line[..at].ends_with('\\') => format!("{}\\{}", &line[..at], &line[at..]),
            _ => line.to_string(),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The card's text with the words that stand out in their type marked
/// (`**bold**`, `*italic*`). Nothing but markers is added, and the backslash
/// before a star that is none.
pub(crate) fn apply(content: &str, paper: &[Letter]) -> String {
    if paper.is_empty() {
        return content.to_string();
    }
    let content = &escape_lone_stars(content);
    let tokens = tokens(content);
    let (mut card, mut starts, mut of) = (Vec::new(), Vec::new(), Vec::new());
    for (k, t) in tokens.iter().enumerate() {
        for (n, c) in t.key.chars().enumerate() {
            card.push(c);
            starts.push(n == 0);
            of.push(k);
        }
    }
    // A token's type is that of its letters, when the paper has them all. (A
    // title keeps its own before an "’s" of the sentence.)
    let mut bold: Vec<usize> = vec![0; tokens.len()];
    let mut italic = bold.clone();
    for (c, place) in paper.iter().zip(matched(paper, &card, &starts)) {
        if let Some(k) = place.map(|j| of[j]) {
            bold[k] += usize::from(c.bold);
            italic[k] += usize::from(c.italic);
        }
    }
    let mut style = vec![(false, false); tokens.len()];
    let mut own = vec![0usize; tokens.len()];
    for (k, t) in tokens.iter().enumerate() {
        let n = t.key.chars().count();
        let text = content[t.at.clone()].trim_end_matches(['.', ',', ';', ':', '?', '!']);
        let of = |n: usize| (n > 0 && bold[k] == n, n > 0 && italic[k] == n);
        style[k] = of(n);
        own[k] = t.at.end;
        if let Some(name) = ["’s", "'s"].iter().find_map(|s| text.strip_suffix(s)).filter(|_| n > 2 && style[k] == (false, false)) {
            style[k] = of(n - 1);
            own[k] = t.at.start + name.len();
        }
    }
    // (The app sets a table's first row in bold itself; a letter in bold at the
    // head of a row is an option's.)
    static RULE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\|(?: *:?-+:? *\|)+ *$").unwrap());
    let rows: Vec<&str> = content.split('\n').collect();
    let heads_table = |line: usize| rows.get(line + 1).is_some_and(|r| RULE_RE.is_match(r));
    let letter = |t: &Token| t.cell.is_some_and(|c| c <= 1) && rows[t.line].split('|').nth(1).is_some_and(|c| c.trim().chars().count() == 1);
    let mut cells: HashMap<(usize, usize), bool> = HashMap::new();
    for (t, s) in tokens.iter().zip(&style).filter(|(t, _)| t.key.chars().any(char::is_alphabetic)) {
        if let Some(cell) = t.cell {
            *cells.entry((t.line, cell)).or_insert(true) &= s.0;
        }
    }
    for (t, s) in tokens.iter().zip(style.iter_mut()) {
        if t.cell.is_some_and(|cell| cells.get(&(t.line, cell)).is_none_or(|&bold| bold && (heads_table(t.line) || letter(t)))) {
            s.0 = false;
        }
    }
    // (A capital alone among italic words is a word of theirs, not a quantity:
    // "*A Doll’s House*", "*Text D is a blog post*".)
    static CAPITAL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\$[A-Z]\$$").unwrap());
    let word = |k: usize| !tokens[k].maths && style[k].1 && tokens[k].key.chars().filter(|c| c.is_alphabetic()).count() >= 3;
    let beside = |k: usize| k > 0 && tokens[k - 1].line == tokens[k].line && word(k - 1) || tokens.get(k + 1).is_some_and(|n| n.line == tokens[k].line) && word(k + 1);
    if let Some(k) = (0..tokens.len()).find(|&k| CAPITAL_RE.is_match(&content[tokens[k].at.clone()]) && !tokens[k].fixed && style[k] == (false, true) && beside(k)) {
        let at = tokens[k].at.clone();
        return apply(&format!("{}{}{}", &content[..at.start], &content[at.start + 1..at.end - 1], &content[at.end..]), paper);
    }
    static PART_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\((?:[a-z]|[ivx]{1,5})\)|\[MCQ:[A-Z]\]|[•●▪■◦○–-])$").unwrap());
    let first = |k: usize| k == 0 || tokens[k - 1].line != tokens[k].line;
    // (The letters of a list of options, and the line numbers of a poem.)
    let begins: Vec<&str> = content.split('\n').map(|l| l.split_whitespace().next().unwrap_or("").trim_end_matches(['.', ')', ':'])).collect();
    let option = |line: usize| {
        let letter = |t: &str| t.as_bytes().first().copied().filter(|c| t.len() == 1 && c.is_ascii_uppercase());
        // (An option can take two lines.)
        let near = |lines: Box<dyn Iterator<Item = usize> + '_>| lines.filter(|&l| !begins[l].is_empty()).take(2).find_map(|l| letter(begins[l]));
        letter(begins[line]).is_some_and(|c| {
            near(Box::new((0..line).rev())).is_some_and(|a| a + 1 == c) || near(Box::new(line + 1..begins.len())).is_some_and(|b| b == c + 1)
        })
    };
    // (The heads of a table whose rows are the options: each repeats them.)
    static HEAD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^(?:- \[MCQ:[A-Z]\]|[A-H])|;) ([^;:]+: )").unwrap());
    let mut heads: HashMap<&str, usize> = HashMap::new();
    for c in content.lines().flat_map(|l| HEAD_RE.captures_iter(l)) {
        *heads.entry(c.get(1).map_or("", |m| m.as_str())).or_default() += 1;
    }
    let head: Vec<std::ops::Range<usize>> = (content.split('\n').scan(0, |at, l| {
        let from = *at;
        *at += l.len() + 1;
        Some((from, l))
    }))
    .flat_map(|(from, l)| HEAD_RE.captures_iter(l).filter_map(|c| c.get(1)).filter(|m| heads[m.as_str()] > 1).map(move |m| from + m.start()..from + m.end()).collect::<Vec<_>>())
    .collect();
    let numbered = |k: usize| tokens.get(k + 1).is_some_and(|n| content[n.at.clone()].starts_with('│'));
    let takes = |k: usize| {
        let (t, text) = (&tokens[k], &content[tokens[k].at.clone()]);
        !t.fixed && !text.contains("[MCQ:") && !head.iter().any(|h| h.contains(&t.at.start)) && !(first(k) && (PART_RE.is_match(text) || option(t.line) || numbered(k))) && !text.contains("__") && !text.contains("..") && !text.contains("[DIAGRAM")
    };
    let mut out = String::with_capacity(content.len() + 64);
    let mut from = 0;
    let mut k = 0;
    while k < tokens.len() {
        let (bold, italic) = style[k];
        // (A formula keeps its own type; it may stand within a run.)
        if !(bold || italic) || !takes(k) || tokens[k].maths {
            k += 1;
            continue;
        }
        let mut last = k;
        let mut n = k + 1;
        while n < tokens.len() && tokens[n].line == tokens[k].line && takes(n) && own[last] == tokens[last].at.end {
            // (Nor over a gap: who speaks, and what they stress.)
            if content[tokens[n - 1].at.end..tokens[n].at.start].contains('\u{2003}') {
                break;
            }
            let through = tokens[n].maths || tokens[n].key.is_empty();
            if style[n] == (bold, italic) && !tokens[n].maths {
                last = n;
            } else if !through {
                break;
            }
            n += 1;
        }
        let run = tokens[k].at.start..own[last];
        // (An italic letter alone is a quantity's, a number alone on its line
        // a page's or a table's.)
        let ends = tokens.get(last + 1).is_none_or(|t| t.line != tokens[last].line);
        let letters = content[run.clone()].chars().filter(|c| c.is_alphabetic()).count();
        // ("which links distance (*d*), force $(F)$": the letter of a quantity,
        // set as the others are: AQA Physics GCSE Jun 2024 P1 Q9.)
        static QUANTITY_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\(([A-Za-z])\)[.,;:?]?$").unwrap());
        // (Not that of a part: "the statistic in part (*b*)", "parts (a) and (b)".)
        let of_part = || {
            let mut before = tokens[..k].iter().rev().map(|t| content[t.at.clone()].to_ascii_lowercase());
            before.find(|t| !matches!(t.as_str(), "and" | "or" | "to") && !QUANTITY_RE.is_match(t)).is_some_and(|t| matches!(t.as_str(), "part" | "parts" | "question" | "questions"))
        };
        if let Some(c) = QUANTITY_RE.captures(&content[run.clone()]).filter(|_| italic && !bold && !first(k) && !of_part()) {
            let at = run.start + c.get(1).map_or(0, |m| m.start());
            out.push_str(&format!("{}${}$", &content[from..at], &c[1]));
            from = at + 1;
            k = last + 1;
            continue;
        }
        if let Some(core) = core(&content[run.clone()]).filter(|_| if letters == 0 { bold && !(first(k) && ends) && tokens[k].cell.is_none() } else { bold || letters > 1 }) {
            let marker = match (bold, italic) {
                (true, true) => "***",
                (true, false) => "**",
                _ => "*",
            };
            out.push_str(&content[from..run.start + core.start]);
            out.push_str(marker);
            out.push_str(&content[run.start + core.start..run.start + core.end]);
            out.push_str(marker);
            from = run.start + core.end;
        }
        k = last + 1;
    }
    out.push_str(&content[from..]);
    join_products(&out)
}

/// Letters set side by side for a product belong to the formula they stand
/// in: "$F =$ *BIl* $\\sin\\theta$" is "$F = BIl \\sin\\theta$". (A word there is a
/// quantity's name: "$P =$ *cost*".)
fn join_products(text: &str) -> String {
    static PRODUCT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$([^$\n]*[=+\-])\$ \*([A-Za-z]{2,4})\*(?: \$([^$\n]*)\$)?").unwrap());
    const NAMES: &str = "rate mass time area work cost note rise run base new old net sum mean max min and or not the is an of in one two size";
    if !text.contains("$ *") {
        return text.to_string();
    }
    let line = |line: &str| {
        // (The dollars before it must close, or what stands between is text.)
        PRODUCT_RE
            .replace_all(line, |c: &regex::Captures| {
                let at = c.get(0).map_or(0, |m| m.start());
                let closed = line[..at].replace("\\$", "").matches('$').count() % 2 == 0;
                // (Four small letters with a vowel among them are a word more
                // often than a product, which "abcd" is.)
                let word = c[2].len() == 4 && c[2].chars().all(|x| x.is_lowercase()) && c[2][1..].contains(['a', 'e', 'i', 'o', 'u', 'y']);
                if !closed || word || NAMES.split(' ').any(|n| n.eq_ignore_ascii_case(&c[2])) {
                    return c[0].to_string();
                }
                format!("${} {}{}$", &c[1], &c[2], c.get(3).map_or(String::new(), |m| format!(" {}", m.as_str())))
            })
            .into_owned()
    };
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// A run without the punctuation round it: the quotes and brackets it stands
/// in, the stop after it. `None` when no letter or digit is left.
fn core(run: &str) -> Option<std::ops::Range<usize>> {
    // (A star written as itself, "\\*Romeo and Juliet", is a note's mark.)
    let star = if run.starts_with("\\*") { 2 } else { 0 };
    let mut a = run.len() - run[star..].trim_start_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '$' | '\\' | '£' | '€')).len();
    // (A bracket that closes within the run opens in it.)
    let pair = |c: char| match c {
        '(' => Some(')'),
        '[' => Some(']'),
        _ => None,
    };
    if run[..a].chars().next_back().and_then(pair).is_some_and(|close| run[a..].contains(close)) {
        a -= 1;
    }
    let mut b = run.len();
    while let Some(c) = run[a..b].chars().next_back() {
        let count = |c: char| run[a..b].matches(c).count();
        let ends = c.is_alphanumeric() || matches!(c, '$' | '%' | '}') || c == ')' && count(')') <= count('(') || c == ']' && count(']') <= count('[');
        if ends {
            break;
        }
        b -= c.len_utf8();
    }
    run[a..b].chars().any(char::is_alphanumeric).then_some(a..b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<Letter> {
        // ("*word" stands for bold, "/word" for italic.)
        let word = |w: &str| {
            let (bold, italic) = (w.starts_with('*'), w.starts_with('/'));
            key(w).enumerate().map(|(n, ch)| Letter { ch, bold, italic, starts: n == 0 }).collect::<Vec<_>>()
        };
        line.split_whitespace().flat_map(word).collect()
    }

    #[test]
    fn words_that_stand_out_are_marked_and_nothing_else_changes() {
        let card = "(a) State *no* change.\n\nWhich is not a unit of energy? Give two reasons.\n\n**[2 marks]**";
        let out = apply(card, &words("a Which is *not a unit of energy Give *two *reasons 2 marks"));
        assert_eq!(out, "(a) State *no* change.\n\nWhich is **not** a unit of energy? Give **two reasons**.\n\n**[2 marks]**");
        assert_eq!(out.replace("**not**", "not").replace("**two reasons**", "two reasons"), card);
    }

    /// WJEC Physics Jun 2022 U5 Q2: F = BIl sin θ, its letters in italics.
    #[test]
    fn letters_set_side_by_side_belong_to_their_formula() {
        assert_eq!(join_products(r"Use $F =$ *BIl* $\sin\theta$ here."), r"Use $F = BIl \sin\theta$ here.");
        assert_eq!(join_products(r"where $E =$ *mgh* and"), r"where $E = mgh$ and");
        assert_eq!(join_products(r"where $N =$ *abcd*, satisfying"), r"where $N = abcd$, satisfying");
        // A word is a quantity's name.
        for text in [r"$P =$ *cost* $+ 2$", r"$v =$ *rate* here", r"It is \$ *BIl* here"] {
            assert_eq!(join_products(text), text);
        }
    }

    #[test]
    fn markers_stand_inside_the_punctuation_round_a_run() {
        let of = |card: &str, line: &str| apply(card, &words(line));
        assert_eq!(of("Discuss ‘Of Mice and Men’, by Steinbeck.", "Discuss /Of /Mice /and /Men by Steinbeck"), "Discuss ‘*Of Mice and Men*’, by Steinbeck.");
        assert_eq!(of("Use your answer to part (d)(i).", "Use your answer to *part *di"), "Use your answer to **part (d)(i)**.");
        assert_eq!(of("Tick (one) box", "Tick *one box"), "Tick **(one)** box");
        assert_eq!(of("the value of $x$ when it is", "the *value *of x *when it is"), "the **value of $x$ when** it is");
        assert_eq!(of("a cost of \\$5 or less", "a cost of *5 or less"), "a cost of **\\$5** or less");
    }

    /// WJEC English Literature Jun 2022: a play's name over the question's
    /// number, which the card leaves out.
    #[test]
    fn a_title_of_one_word_before_the_number_keeps_its_type() {
        let paper = words("*Macbeth 1 a Read the extract on the opposite page");
        assert_eq!(apply("Macbeth\n\n(a) Read the extract on the opposite page.", &paper), "**Macbeth**\n\n(a) Read the extract on the opposite page.");
        let paper = words("*Henry *V 1 a Read the extract on the opposite page");
        assert_eq!(apply("Henry V\n\n(a) Read the extract on the opposite page.", &paper), "**Henry V**\n\n(a) Read the extract on the opposite page.");
    }

    #[test]
    fn tables_code_and_labels_take_no_markers() {
        let card = "(b) Copy it.\n```\nnot x\n```\n- [MCQ:A] not here\nBut not `x + not` there";
        let out = apply(card, &words("*b Copy it *not x *A *not here But *not x *not there"));
        assert_eq!(out, card.replace("] not here", "] **not** here").replace("But not", "But **not**"));
    }

    /// OCR Citizenship 2023 Q22: the rows of a table as options, each with the
    /// table's headings.
    #[test]
    fn a_heading_repeated_by_each_option_takes_no_markers() {
        for option in ["", "- [MCQ:"] {
            let row = |l: &str, end: &str| format!("{option}{l}{} To stand: she is a member; To win: {end}", if option.is_empty() { "" } else { "]" });
            let card = format!("Which row is right?\n{}\n{}", row("A", "half the vote"), row("B", "the most votes"));
            assert_eq!(apply(&card, &words("Which row is right *To *stand *To *win *A she is a member half the vote *B she is a member the most votes")), card);
        }
    }

    #[test]
    fn a_table_s_words_are_marked_but_for_its_first_row() {
        let card = "|  | Name used |\n| --- | --- |\n| Group A | Daphnia magna, which do not swim |\n| 4 | X |";
        let out = apply(card, &words("*Name *used *Group *A /Daphnia /magna which do *not swim 4 *X"));
        assert_eq!(out, card.replace("Daphnia magna", "*Daphnia magna*").replace("do not", "do **not**").replace("Group A", "**Group A**").replace("X", "**X**"));
        let card = "|  | Sales (£000s) |\n| --- | --- |\n| 2019 | (£000s) |";
        assert!(apply(card, &words("Sales (£000s) 2019 *(£000s)")).ends_with("| 2019 | **(£000s)** |"));
        // The letters of a table of options.
        let card = "|  | Gas |\n| --- | --- |\n| A | argon |\n| B | neon |";
        assert_eq!(apply(card, &words("*Gas *A argon *B neon")), card);
    }

    #[test]
    fn the_letter_of_a_quantity_is_set_as_one() {
        let card = "which links distance (d), force $(F)$ and moment";
        assert_eq!(apply(card, &words("which links distance /d force /F and moment")), card.replace("(d)", "($d$)"));
        assert_eq!(apply(card, &words("which links distance d force /F and moment")), card);
        // The letter of a part is no quantity's.
        let card = "than the statistic in part (b). She concludes";
        assert_eq!(apply(card, &words("than the statistic in part /b She concludes")), card);
        let card = "Use parts (a) and (b) to find the total.";
        assert_eq!(apply(card, &words("Use parts /a and /b to find the total")), card);
    }

    #[test]
    fn a_title_keeps_its_type_before_an_s_of_the_sentence() {
        assert_eq!(apply("Explain Ocado’s sales, and Hamlet’s.", &words("Explain /Ocado s sales and /Hamlet s")), "Explain *Ocado*’s sales, and *Hamlet*’s.");
        assert_eq!(apply("\\* The laws were not effective", &words("The laws were *not effective")), "\\* The laws were **not** effective");
    }

    #[test]
    fn a_text_the_card_words_differently_is_left_alone() {
        assert_eq!(apply("Quite another text altogether", &words("State *two reasons why")), "Quite another text altogether");
    }
}
