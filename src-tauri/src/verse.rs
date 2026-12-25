//! The places of the lines of verse and drama.
//!
//! A line set in from its neighbours says something: a speech begins in the
//! middle of the verse line another speaker left ("My dearest love," under
//! "The future in the instant."), a couplet or a song stands apart. A card's
//! text is read and checked line by line without it, and the last step puts it
//! back as wide spaces before the line.

use regex::Regex;
use std::sync::LazyLock;

use crate::layout::{plain_line, LayoutLine, LayoutPage, LayoutQuestion};

/// The room one em takes on a card.
const EM: char = '\u{2003}';
/// The furthest a line is set in on a card: a narrow one has no room for more.
const MOST: usize = 14;

/// The letters of a line of prose, at the least: one of verse can open another.
const LONG: usize = 40;

fn key(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A line of verse or drama and its place on the card.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    /// The line, by its letters.
    letters: String,
    /// How far it is set in; a speech, from the name before it.
    ems: usize,
    /// The letters of the speaker's name that opens it, apart from the speech.
    name: usize,
}

/// The lines of a question's verse that are set in, and those of its speeches.
pub(crate) fn indents(pages: &[LayoutPage], q: &LayoutQuestion) -> Vec<Place> {
    let turns = speeches(pages, q);
    if !turns.is_empty() {
        return turns;
    }
    let mut out = Vec::new();
    let mut from = 0;
    while from < q.lines.len() {
        // A block: lines of one pitch, one under another on a page.
        let mut to = from + 1;
        while to < q.lines.len() && follows(pages, q.lines[to - 1], q.lines[to]) {
            to += 1;
        }
        out.extend(block_indents(pages, &q.lines[from..to]));
        from = to;
    }
    out
}

/// How far the lines of a speech are set in from the speakers' names.
const SPEECH: usize = 2;

/// Whether what stands before a speech names its speaker ("JULIET", "Don
/// John:", "1 SENATOR"), by its characters without the spaces.
fn is_name(name: &str) -> bool {
    let name = name.strip_suffix(':').unwrap_or(name);
    let name = name.strip_prefix(|c: char| c.is_ascii_digit()).unwrap_or(name);
    name.chars().count() >= 3 && name.starts_with(char::is_uppercase) && name.chars().all(|c| c.is_alphabetic() || matches!(c, '’' | '\'' | '.' | '-'))
}

/// The lines of a passage of drama whose speakers are named in a column of
/// their own ("JULIET    Indeed I never shall be satisfied", the lines after it
/// under "Indeed"): the names stay at the edge, with room after them, and the
/// speeches are set in from them.
fn speeches(pages: &[LayoutPage], q: &LayoutQuestion) -> Vec<Place> {
    static DIRECTION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[?(?:Re-)?(?:[Ee]nter|Exit|Exeunt)\b").unwrap());
    let line = |(p, l): (usize, usize)| &pages[p].lines[l];
    // The letters of the name that opens a line, and where its speech starts.
    let named = |(p, l): (usize, usize)| -> Option<(usize, f32, f32)> {
        let of = &pages[p].lines[l];
        let mut runs: Vec<_> = pages[p].runs.iter().filter(|r| r.line == Some(l)).collect();
        runs.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
        let gap = runs.windows(2).position(|w| w[1].rect[0] - w[0].rect[2] >= 0.9 * of.size.max(4.0))?;
        let t = plain_line(&of.text);
        let printed: usize = runs[..=gap].iter().map(|r| r.chars).sum();
        let name: String = t.chars().filter(|c| !c.is_whitespace()).take(printed).collect();
        (is_name(&name) && printed <= 24).then(|| (name.chars().filter(|c| c.is_alphanumeric()).count(), runs[0].rect[0], runs[gap + 1].rect[0]))
    };
    let names: Vec<((usize, usize), (usize, f32, f32))> = q.lines.iter().filter_map(|&x| Some((x, named(x)?))).collect();
    let mut out = Vec::new();
    let pages_with: std::collections::BTreeSet<usize> = names.iter().map(|n| n.0 .0).collect();
    let (mut speakers, mut verse, mut capitals) = (0, 0, 0);
    for p in pages_with {
        // The column its speeches start in: that of most of the names' lines.
        // (A speech may begin further in, in the middle of the verse line another
        // speaker left.)
        let at = |x: f32| q.lines.iter().filter(|&&l| l.0 == p && (line(l).x0 - x).abs() <= 2.5).count();
        let Some(&(_, (_, edge, speech))) = names.iter().filter(|n| n.0 .0 == p).max_by_key(|n| at(n.1 .2)) else { continue };
        let first = names.iter().filter(|(l, n)| l.0 == p && (n.1 - edge).abs() <= 2.5).map(|n| line(n.0).y0).fold(f32::MAX, f32::min);
        // (A speech still open from the page before goes on over the first name.)
        let goes_on = !out.is_empty();
        let mut last = first;
        for &x in q.lines.iter().filter(|x| x.0 == p) {
            let l = line(x);
            let from_name = named(x).filter(|n| n.2 >= speech - 2.5 && (n.1 - edge).abs() <= 2.5);
            let of_speech = l.x0 >= speech - 2.5 && l.x0 <= speech + 0.4 * pages[p].width && l.y0 - last <= 4.0 * l.size.max(4.0) && l.y1 < pages[p].height;
            // (A direction at the edge in the middle of a speech does not end it.)
            if from_name.is_none() && (l.x0 - edge).abs() <= 2.5 && l.y0 - last <= 4.0 * l.size.max(4.0) && DIRECTION_RE.is_match(&plain_line(&l.text)) {
                last = last.max(l.y0);
                continue;
            }
            if l.code || l.text.contains(['|', '\n']) || from_name.is_none() && !(of_speech && (l.y0 >= first || goes_on)) {
                continue;
            }
            last = last.max(l.y0);
            let t = plain_line(&l.text);
            let letters = key(&t);
            let set_in = |x: f32| (SPEECH + ((x - speech) / l.size.max(4.0)).round().max(0.0) as usize).min(MOST);
            match from_name {
                Some((name, _, x)) => {
                    speakers += 1;
                    out.push(Place { letters, ems: set_in(x), name });
                }
                None => {
                    verse += 1;
                    capitals += usize::from(t.chars().find(|c| c.is_alphabetic()).is_some_and(char::is_uppercase));
                    out.push(Place { letters, ems: set_in(l.x0), name: 0 });
                }
            }
        }
    }
    // (Prose runs on, and a list of terms has no lines of verse.)
    // (One speaker's speech is longer: "KING   Once more unto the breach …".)
    let in_verse = (speakers >= 2 && verse >= 4 || speakers == 1 && verse >= 8) && 5 * capitals >= 4 * verse;
    // (A scene in prose: several turns, some of them longer than their line.)
    let in_prose = speakers >= 4 && verse >= 2;
    if in_verse || in_prose { out } else { Vec::new() }
}

fn follows(pages: &[LayoutPage], above: (usize, usize), below: (usize, usize)) -> bool {
    let line = |(p, l): (usize, usize)| &pages[p].lines[l];
    let step = line(below).baseline - line(above).baseline;
    above.0 == below.0 && step > 0.0 && step <= 1.7 * line(below).size.max(4.0)
}

fn block_indents(pages: &[LayoutPage], block: &[(usize, usize)]) -> Vec<Place> {
    let runs_on = |&(p, l): &(usize, usize)| pages[p].flow.contains_key(&l) || pages[p].flow.values().any(|&u| u == l);
    let text = |l: &LayoutLine| !l.text.contains(['\t', '|', '\n', '$']) && !plain_line(&l.text).trim_start().starts_with(['•', '●', '–', '[']) && !PART_RE.is_match(plain_line(&l.text).trim_start());
    // (A part's label, and no direction: "(To Juliet) I have provided for you".)
    static PART_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\([^)]{0,4}\)").unwrap());
    static CAPTION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:Fig|Figure|Table|Source|Extract|Text)\b\.? ?[0-9A-Z]").unwrap());
    // (Verse: short lines, most of them opening with a capital, that do not
    // run on.)
    let lines: Vec<&LayoutLine> = block.iter().map(|&(p, l)| &pages[p].lines[l]).collect();
    let opens = |l: &LayoutLine| plain_line(&l.text).chars().find(|c| c.is_alphabetic()).is_some_and(char::is_uppercase);
    let short = lines.iter().filter(|l| l.text.split_whitespace().count() <= 11).count();
    let capitals = lines.iter().filter(|l| opens(l)).count();
    // (No program, and no names of pictures.)
    if lines.iter().any(|l| l.code || CAPTION_RE.is_match(&plain_line(&l.text))) {
        return Vec::new();
    }
    if lines.len() < 6 || 5 * short < 4 * lines.len() || 5 * capitals < 4 * lines.len() || 4 * block.iter().filter(|x| runs_on(x)).count() > lines.len() {
        return Vec::new();
    }
    // The verse's own edge: where most of its lines start.
    let at = |x: f32| lines.iter().filter(|l| (l.x0 - x).abs() <= 2.0).count();
    let Some(edge) = lines.iter().map(|l| l.x0).max_by_key(|&x| at(x)) else { return Vec::new() };
    if 2 * at(edge) < lines.len() {
        return Vec::new();
    }
    // (Speeches under their speakers' names, each on a line of its own, are set
    // in from the names: "DESDEMONA", and under it "  A guiltless death I die.")
    let speaker = |l: &LayoutLine| plain_line(&l.text).split_whitespace().next().is_some_and(|w| w.chars().count() >= 3 && w.chars().all(|c| c.is_uppercase() || matches!(c, '’' | '\'' | '-')));
    let names = lines.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
    let edge = if lines.iter().filter(|l| l.x0 - names <= 2.0).all(|l| speaker(l)) { names } else { edge };
    // (Every line, those at the edge too: a refrain can be printed both ways.)
    let ems = |l: &LayoutLine| if l.x0 - edge >= 0.9 * l.size { (((l.x0 - edge) / l.size.max(4.0)).round() as usize).min(MOST) } else { 0 };
    let lines: Vec<Place> = lines.iter().filter(|l| text(l)).map(|l| Place { letters: key(&plain_line(&l.text)), ems: ems(l), name: 0 }).collect();
    if lines.iter().any(|l| l.ems > 0) { lines } else { Vec::new() }
}

/// A line with `ems` of room after the `name` letters it opens with.
fn name_apart(line: &str, name: usize, ems: usize) -> String {
    let mut left = name;
    let end = line.char_indices().find(|&(_, c)| {
        let counted = left == 0;
        left -= usize::from(c.is_alphanumeric() && left > 0);
        counted && c.is_whitespace()
    });
    match end {
        Some((at, _)) => format!("{}{}{}", &line[..at], EM.to_string().repeat(ems), line[at..].trim_start()),
        _ => line.to_string(),
    }
}

/// The card's text with those lines set in.
pub(crate) fn set_in(content: &str, indents: &[Place]) -> String {
    if indents.is_empty() {
        return content.to_string();
    }
    let mut next = 0;
    let mut fenced = false;
    let lines = content.split('\n').map(|line| {
        fenced ^= line.trim_start().starts_with("```");
        // (A counted line has its number before it.)
        let words = line.split_once(" │ ").filter(|(n, _)| n.bytes().all(|b| b.is_ascii_digit())).map_or(line, |(_, t)| t);
        let own = key(words);
        // (A speech in prose may run on: it is known by its first printed line.)
        let is = |p: &Place| p.letters == own || p.letters.len() >= LONG && own.starts_with(&p.letters);
        let found = indents[next..].iter().position(|p| !own.is_empty() && is(p)).filter(|_| !fenced);
        let Some(k) = found else { return line.to_string() };
        let Place { ems, name, .. } = indents[next + k];
        next += k + 1;
        let at = line.len() - words.len();
        match name {
            0 => format!("{}{}{}", &line[..at], EM.to_string().repeat(ems), words),
            _ => format!("{}{}", &line[..at], name_apart(words, name, ems)),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::{is_name, set_in, Place};

    fn place((letters, ems): (&str, usize)) -> Place {
        Place { letters: letters.to_string(), ems, name: 0 }
    }

    #[test]
    fn a_speaker_stands_apart_from_the_speech() {
        let speech = [Place { letters: "portiayouseeme".into(), ems: 2, name: 6 }, place(("suchasiam", 2)), Place { letters: "ladycapuletwell".into(), ems: 3, name: 11 }];
        assert_eq!(set_in("Portia You see me,\nSuch as I am.\nLADY CAPULET\u{2003}\u{2003}Well,", &speech), "Portia\u{2003}\u{2003}You see me,\n\u{2003}\u{2003}Such as I am.\nLADY CAPULET\u{2003}\u{2003}\u{2003}Well,");
    }

    #[test]
    fn a_speaker_is_named_as_the_paper_prints_names() {
        for name in ["JULIET", "SIRANDREW", "DonJohn:", "1SENATOR", "O’Brien", "Mrs.Page"] {
            assert!(is_name(name), "{name}");
        }
        for other in ["K:", "12", "2024:", "(a)", "price:", "£5:", "x=1"] {
            assert!(!is_name(other), "{other}");
        }
    }

    #[test]
    fn a_speech_in_prose_that_runs_on_stands_apart_from_its_speaker() {
        let speech = [Place { letters: "marianobodyhastoldmethatthisisthewaytothesea".into(), ems: 2, name: 5 }];
        assert_eq!(set_in("Maria: Nobody has told me that this is the way to the sea. I had to ask.", &speech), "Maria:\u{2003}\u{2003}Nobody has told me that this is the way to the sea. I had to ask.");
        // (A short line opens many others.)
        assert_eq!(set_in("Row on, row on again.", &[Place { letters: "rowon".into(), ems: 2, name: 0 }]), "Row on, row on again.");
    }

    #[test]
    fn a_line_set_in_on_the_page_is_set_in_on_the_card() {
        let indents = [("mydearestlove", 3), ("andwhengoeshence", 5)].map(place);
        assert_eq!(
            set_in("The future in the instant.\n*My dearest* love,\nDuncan comes.\n5 │ And when goes hence?", &indents),
            "The future in the instant.\n\u{2003}\u{2003}\u{2003}*My dearest* love,\nDuncan comes.\n5 │ \u{2003}\u{2003}\u{2003}\u{2003}\u{2003}And when goes hence?"
        );
        assert_eq!(set_in("My dearest love", &[]), "My dearest love");
        // A refrain at the edge the first time, and set in the second.
        let refrain = [("rowon", 0), ("thetidewasout", 0), ("rowon", 2)].map(place);
        assert_eq!(set_in("Row on,\nthe tide was out,\nrow on.", &refrain), "Row on,\nthe tide was out,\n\u{2003}\u{2003}row on.");
    }
}
