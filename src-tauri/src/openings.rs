//! What a paper prints between two questions.
//!
//! A question owns the lines from its number to the next one, but the last of
//! those lines are often printed for the question that follows: the title of
//! its set text, the scenario or the extracts it asks about, "Or," between
//! alternatives, a section's heading and instructions. This pass finds where
//! a question ends, hands what follows to the questions it is printed for,
//! and leaves out the instructions to the candidate.

use std::collections::HashSet;
use std::sync::LazyLock;

use crate::layout::{plain_line, AheadWindow, FurnitureKind, LayoutLine, LayoutMap, LayoutPage, LayoutQuestion};

type Pos = (usize, usize);

fn rx(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).unwrap()
}

/// One question's place: its page, and the line its first row opens with.
pub(crate) struct Head {
    pub page: usize,
    pub opens: usize,
    pub number: u32,
    /// The top of its first row.
    pub top: f32,
}

/// (As the language papers print it too: "Sección A".)
const SECTION_WORD: &str = "(?:section|secci[óo]n|sec?[cç][ãa]o|sezione|abschnitt)";
/// "SECTION B", "Section B: Poetry", "End of Section A".
static SECTION_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(&format!(r"(?i)^(?:end\s+of\s+)?{SECTION_WORD}\s+(?:[a-h]|[1-9])\b")));
static BARE_SECTION_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(&format!(r"(?i)^(?:end\s+of\s+)?{SECTION_WORD}\s+[a-z0-9]{{1,2}}\s*\.?$")));
/// A label numbering the parts of a paper, over the questions of each.
static GROUP_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)^(?:part|option|context|essay)\s+(?:[a-h]|\d{1,2})(?:\s+total\s+for\s+this\b.*)?$"));
static CHOICE_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)^(?:(?:and\s+)?either|or)\s*[,:]?$"));
static EITHER_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)^(?:and\s+)?either\s*[,:]?$"));
static OR_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)^or\s*[,:]?$"));
/// The allocation closing a line.
static MARK_END_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| rx(r"(?i)(?:\[\s*\d{1,2}(?:\s*[+x×]\s*\d{1,2})*\s*(?:marks?|qer)?\s*\]\s*\*?|\(\s*\d{1,2}\s*(?:marks?)?\s*\))\s*$"));
/// What a paper calls its total: CIE prints a language paper's in that language.
pub(crate) const TOTAL_WORD: &str = "(?:total|gesamtpunktzahl)";
static TOTAL_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    rx(&[r"(?i)^\(?\s*total\s+for\s+question\s*\d{0,3}\s*(?:is|=)\s*\d{1,3}\s*marks?\s*\)?\.?$|^\[\s*", TOTAL_WORD, r"\s*:?\s*\d{1,3}\s*(?:marks?)?\s*\]$|\(\s*total\s+\d{1,3}\s*marks?\s*\)\.?$|^end\s+of\s+question\s+\d{1,2}\.?$"].concat())
});
/// The start of an instruction to the candidate, about the paper and not
/// the question.
static INSTRUCTION_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)^(?:",
        r"answer\b|choose\b|you\s+(?:are\s+(?:advised|reminded|going)|should|must|may|will|need|can)\b|write\s+(?:your|in\s+full|about\s+\d)|we\s+(?:recommend|advise)\b|spend\b",
        r"|some\s+questions\b|if\s+you\b|do\s+not\b|begin\s+your\b|indicate\b|there\s+(?:is|are)\s+(?:a\s+total\b|\d+\s+(?:questions?|marks?|parts|sections)\b)|each\s+(?:of\s+questions?|questions?|essay|part)\b|for\s+each\s+question\b|use\s+the\s+data\s+to\s+support\b",
        r"|for\s+(?:the\s+)?(?:multiple|questions?\s+with)\b|where\s+prescribed\b|in\s+(?:your|this)\s+(?:response|answers?|section)\b|in\s+(?:both\s+)?part\s*\(|in\s+part\s+\(",
        r"|the\s+(?:first|last|next)\s+(?:two|three|four)\s+questions\b|open-response\b|all\s+(?:multiple\s+choice\s+)?questions\b|the\s+maximum\s+mark\b|the\s+extract\s+will\b|(?:first|second)\s+viewing\b|instructions\s+to\s+candidates\b|this\s+extract\s+relates\b|questions?\s+(?:and\s+answers\s+in\b|\d.*\bdo\s+not\s+require\b)",
        r"|(?:type|enter|save)\s+your\s+(?:answers?|work|program)\b.*\b(?:document|intervals)\b|spelling,\s+punctuation\b|translation\s+into\b|for\s+this\s+section,\s+you\s+(?:should|must)\b|please\s+turn\b|questions\s+continue\b|(?:cross|shade|tick|put\s+a\s+cross)\b|read\s+(?:each|every|all\s+the)\s+questions?\b",
        r"|up\s+to\s+\d+\s+marks\s+are\b|beantworten\s+sie\b|(?:responde|contesta)\s+(?:a\s+)?una\s+pregunta\b|r[ée]pondez\s+à\s+une\s+question\b|summary\s+question\b|leave$|blank$|there\s+are\s+no\s+questions\b|before\s+you\s+(?:start|choose|begin)\b|passage\s+\S+\s*=",
        r")"
    ))
});
/// What an instruction about the paper speaks of. A passage that has begun can
/// say "if you" or "do not" too.
static OF_PAPER_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    rx(r"(?i)\b(?:questions?|answers?|answered|marks?|marked|minutes|sections?|essays?|credit|booklets?|candidates?|responses?|examiners?|sources?|extracts?|passages?|texts?|spelling|dictionar(?:y|ies)|page|calculator|one\s+of\s+the\s+following|save\s+(?:this|your)|box(?:es)?\s+below)\b")
});
/// An instruction that sends the candidate to a source.
static LEAD_IN_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    rx(r"(?i)^(?:you\s+(?:should|must|will\s+need\s+to|need\s+to)\s+)?(?:read|study|look\s+at|use|refer\s+to|in\s+the\s+\w+\s+booklet|for\s+this\s+section,\s+you\s+will\s+need)\b.*\b(?:sources?|extracts?|texts?|passages?|figures?|tables?|items?|articles?|case\s+study|scenario|data|information|inserts?|booklets?|material|poems?|interpretations?)\b")
});
/// A labelled source, or its heading.
static LABEL_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| rx(r"(?i)\b(source|extract|text|figure|fig|table|item|passage|interpretation|resource|document|data)s?\.?\s+([A-Z]\b|\d{1,2}(?:\.\d{1,2})?[a-z]?\b)((?:\s*(?:,|and|or|to|–|-|&)\s*(?:[A-Z]\b|\d{1,2}(?:\.\d{1,2})?\b))*)"));
static BARE_LABEL_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"^(?i:source|extract|text|item|passage)\s+(?:[A-Z]|\d{1,2})$"));
/// An instruction for each of the alternatives under it: "Escribe una
/// redacción de 200 a 250 palabras sobre una de las tareas siguientes".
static ONE_OF_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    rx(r"(?i)\b(?:one\s+of\s+the\s+(?:following\s+)?(?:tasks|questions|topics|titles)(?:\s+below)?\b|un[ao]\s+de\s+l[ao]s\s+(?:tareas|preguntas|temas|t[íi]tulos)(?:\s+siguientes)?\b|l['’]?\s*un[e]?\s+des\s+(?:sujets|questions|t[âa]ches|titres)(?:\s+suivante?s)?\b|eine[sr]?\s+der\s+folgenden\s+(?:themen|aufgaben|fragen)\b)")
});
/// What an instruction asks of the answer itself: its length, the texts it
/// may be about, and what its marks are for.
static TASK_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    rx(r"(?i)\bwrite\s+(?:about\s+|between\s+|an?\s+\w+\s+of\s+)?(?:about\s+|between\s+)?\d{2,3}\s*(?:to|and|–|-)\s*\d{2,3}\s+words\b|\b(?:must|can|should)\s+write\s+about\s+(?:\w+\s+){0,3}texts?\b|\btexts?\s+must\s+(?:be|have)\b|^up\s+to\s+\d+\s+marks\s+are\s+available\s+for\s+the\s+(?:content|style)\b|^you\s+should\s+include\s+(?:\w+\s+)?diagrams?\b|^you\s+(?:should|must|will\s+need\s+to|need\s+to)\s+use\b.*\bthis\s+question\b|^you\s+must\s+tick\b.*\bto\s+(?:indicate|show)\b|\bthe\s+scenarios\s+are\s+not\s+related\b|^in\s+your\s+(?:response|answer)s?\s+to\s+this\s+section,?\s+you\s+(?:must|should)\b|^in\s+your\s+(?:response|answer)s?,?\s+you\s+(?:must|should)\s+(?:make\s+connections|refer\s+to|draw\s+on|compare)\b|\byou\s+are\s+(?:also\s+)?required\s+to\b")
});
/// "Or" between the alternatives of a language paper.
static FOREIGN_OR_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"^(?:O|OU|Ou|ODER|Oder|O\s+BIEN|O\s+bien)\s*[,:]?$"));
static OPTION_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"^\(?[A-H][).]?(?:\s|$)"));
static PART_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"^(?:\d{1,2}\s+)?\(?(?:[a-h]|i{1,3}|iv|v|vi{1,3})\)(?:\s|$)"));

fn at<'a>(pages: &'a [LayoutPage], (p, l): Pos) -> &'a LayoutLine {
    &pages[p].lines[l]
}

fn words(pages: &[LayoutPage], x: Pos) -> String {
    // (Eduqas underlines the headings of its scenarios.)
    plain_line(&at(pages, x).text.replace("\\underline{", "").replace("\\text{", "")).trim().to_string()
}

fn is_section(line: &LayoutLine, t: &str) -> bool {
    BARE_SECTION_RE.is_match(t) || line.bold_lead && t.chars().count() <= 90 && !t.ends_with(',') && SECTION_RE.is_match(t)
}

/// The line `x`, which reads `t`, is an "either" or an "or" between questions.
/// (A lone "O" is one only under an instruction to choose, in its language:
/// it names the origin of a graph too.)
fn is_choice(pages: &[LayoutPage], x: Pos, t: &str) -> bool {
    CHOICE_RE.is_match(t) || FOREIGN_OR_RE.is_match(t) && pages[x.0].lines.iter().any(|l| ONE_OF_RE.is_match(&plain_line(&l.text)))
}

/// The line `x`, which reads `t`, opens an option. "A View from the Bridge"
/// opens with an article: no line that starts with "B" comes soon after it.
fn is_option(pages: &[LayoutPage], x: Pos, t: &str) -> bool {
    let article = || t.starts_with("A ") && !pages[x.0].lines.iter().skip(x.1 + 1).take(4).any(|l| plain_line(&l.text).trim_start_matches(['(', ' ']).starts_with('B') && OPTION_RE.is_match(plain_line(&l.text).trim()));
    OPTION_RE.is_match(t) && !article()
}

/// A heading: one short bold line that is no option, part or sentence.
fn is_title(pages: &[LayoutPage], x: Pos, t: &str) -> bool {
    let line = at(pages, x);
    line.bold_lead
        && !line.code
        && t.chars().filter(|c| c.is_alphabetic()).count() >= 3
        && t.chars().count() <= 120
        && !t.ends_with('.')
        && !t.starts_with(['•', '|'])
        && !is_option(pages, x, t)
        && !PART_RE.is_match(t)
        && !MARK_END_RE.is_match(t)
}

/// The line names question `n`: "Question 3 is about Text 2", "Questions 12
/// and 13 are based on the following data".
fn names_question(t: &str, n: u32) -> bool {
    named_questions(t).contains(&n)
}

/// Opens with the questions it is for: "Questions 1–5", "Fragen 1–8".
static COUNTED_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)^(?:questions?|preguntas?|fragen?|domande|perguntas?)\b"));

fn named_questions(t: &str) -> Vec<u32> {
    static NAMES_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\b(?:questions?(?:\s+parts?)?|preguntas?|fragen?|domande|perguntas?)\s+0?(\d{1,2})((?:\s*(?:,|and|or|to|–|-|\b(?:a|à|bis|y|o|e|et|ou|und|oder)\b)\s*(?:question\s+)?0?\d{1,2}\b)*)"));
    static NUMBER_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)(to|–|-|,|and|or|à|a|bis|y|o|et|e|ou|und|oder)?\s*(?:question\s+)?0?(\d{1,2})"));
    let mut out: Vec<u32> = Vec::new();
    for c in NAMES_RE.captures_iter(t) {
        let Ok(first) = c[1].parse::<u32>() else { continue };
        out.push(first);
        for n in NUMBER_RE.captures_iter(&c[2]) {
            let Ok(v) = n[2].parse::<u32>() else { continue };
            let last = *out.last().unwrap_or(&v);
            if n.get(1).is_some_and(|w| matches!(w.as_str().to_lowercase().as_str(), "to" | "–" | "-" | "a" | "à" | "bis")) && v > last {
                out.extend(last + 1..=v);
            } else {
                out.push(v);
            }
        }
    }
    out
}

/// The labels of sources a text prints or names: ("extract", "A"). A range
/// ("Extracts A to C") names each.
fn labels(t: &str) -> HashSet<(String, String)> {
    static NEXT_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(to|–|-|,|and|or|&)\s*([A-Z]\b|\d{1,2}(?:\.\d{1,2})?\b)"));
    let mut out = HashSet::new();
    for c in LABEL_RE.captures_iter(t) {
        let kind = match c[1].to_lowercase().as_str() {
            "fig" => "figure".to_string(),
            k => k.to_string(),
        };
        // ("source a day": the letter of a label is a capital.)
        if c[2].len() == 1 && c[2].chars().all(|x| x.is_ascii_lowercase()) {
            continue;
        }
        let mut last = c[2].to_string();
        out.insert((kind.clone(), last.clone()));
        for n in NEXT_RE.captures_iter(&c[3]) {
            let v = n[2].to_string();
            if matches!(&n[1], "to" | "–" | "-") && last.len() == 1 && v.len() == 1 {
                for b in last.as_bytes()[0]..=v.as_bytes()[0] {
                    out.insert((kind.clone(), (b as char).to_string()));
                }
            }
            out.insert((kind.clone(), v.clone()));
            last = v;
        }
    }
    out
}

/// The lines between two questions, and what they hold.
struct Gap<'a> {
    pages: &'a [LayoutPage],
    lines: Vec<Pos>,
    head: &'a Head,
    /// The first row of the question before.
    first: String,
    /// The sources the question that follows names.
    asked_next: HashSet<(String, String)>,
}

impl Gap<'_> {
    fn t(&self, i: usize) -> String {
        words(self.pages, self.lines[i])
    }

    fn line(&self, i: usize) -> &LayoutLine {
        at(self.pages, self.lines[i])
    }

    /// Where the question before ends, and what follows is printed for the
    /// next one: its index in `lines`, or `None` when they all are its own.
    fn boundary(&self) -> Option<usize> {
        let n = self.lines.len();
        let mark = |i: usize| MARK_END_RE.is_match(&self.t(i));
        let total = |i: usize| TOTAL_RE.is_match(&self.t(i));
        // A section heading ends it: a bare one always, one with a title
        // once the question has printed an allocation or at the top of a
        // page.
        let section = (0..n).find(|&i| {
            let t = self.t(i);
            is_section(self.line(i), &t) && (BARE_SECTION_RE.is_match(&t) || self.opens_page(i) || (0..i).any(|j| mark(j) || total(j)))
        });
        let n = section.unwrap_or(n);
        // Its printed total, or its last allocation, ends what it asks.
        let last_total = (0..n).rev().find(|&i| total(i));
        let done = (0..n).rev().find(|&i| mark(i) || total(i));
        if let Some(t) = last_total.filter(|t| Some(*t) == done && t + 1 < self.lines.len()) {
            return Some(t + 1);
        }
        let from = done.map_or(1, |d| d + 1);
        let mut found: Vec<usize> = section.into_iter().collect();
        // A line about the next question.
        found.extend((from..n).find(|&i| done.is_some() && self.names_next(i)));
        // "Or," and the headings around it.
        let closing = |i: usize| (i..n).all(|j| self.heading_like(j));
        if let Some(c) = (from..n).find(|&i| is_choice(self.pages, self.lines[i], &self.t(i)) && (done.is_some() || closing(i))) {
            let mut c = c;
            // (A bracketed note under a title goes with it.)
            let note = |i: usize| self.t(i).starts_with('(') && self.t(i).ends_with(')');
            while c > from && self.same_page(c - 1, c) && (self.heading_like(c - 1) || c > from + 1 && note(c - 1) && self.heading_like(c - 2)) {
                c -= 1;
            }
            found.push(c);
        }
        // What the next question's page prints above it, when this one
        // finished on a page before. (An option or a part there is its own.)
        if let Some(d) = done {
            if self.lines[d].0 < self.head.page {
                if let Some(i) = (from..n).find(|&i| self.lines[i].0 == self.head.page) {
                    // (Nor is a table or a figure it sends its reader to.)
                    let asked = labels(&(0..=d).fold(self.first.clone(), |a, j| a + "\n" + &self.t(j)));
                    let shown = (i..n).filter_map(|j| heads_source(self.line(j)).map(|_| labels(&self.t(j)))).flatten().any(|l| asked.contains(&l));
                    if !shown && !(i..n).any(|j| is_option(self.pages, self.lines[j], &self.t(j)) || PART_RE.is_match(&self.t(j))) {
                        found.push(i);
                    }
                }
            }
        }
        // A source on a page of its own, after a question that is finished and
        // does not name it, for the next one, which does (AQA Media Studies
        // Jun 2023: "Figure 1" over a page, "Figure 2" and the question on
        // both over the page after it).
        if let Some(d) = done {
            let asked = labels(&(0..=d).fold(self.first.clone(), |a, j| a + "\n" + &self.t(j)));
            let for_next = |i: usize| {
                let named = labels(&self.t(i));
                self.lines[i].0 > self.lines[d].0 && heads_source(self.line(i)).is_some() && !named.is_empty() && named.iter().all(|l| self.asked_next.contains(l) && !asked.contains(l))
            };
            found.extend((from..n).find(|&i| for_next(i)));
        }
        // The headings just above the next question.
        let mut h = n;
        while section.is_none() && h > from && self.heading_like(h - 1) && self.lines[h - 1].0 == self.head.page {
            h -= 1;
        }
        if h < n && section.is_none() {
            found.push(h);
        }
        found.into_iter().min()
    }

    /// The first line of its page, but for a page number.
    fn opens_page(&self, i: usize) -> bool {
        let (p, l) = self.lines[i];
        (0..l).all(|k| words(self.pages, (p, k)).chars().all(|c| c.is_ascii_digit() || c == ' '))
    }

    fn same_page(&self, a: usize, b: usize) -> bool {
        self.lines[a].0 == self.lines[b].0
    }

    fn heading_like(&self, i: usize) -> bool {
        let t = self.t(i);
        is_choice(self.pages, self.lines[i], &t) || is_title(self.pages, self.lines[i], &t)
    }

    fn names_next(&self, i: usize) -> bool {
        let t = self.t(i);
        // At the start of its line: "Question 3 is about Text 2", "Read
        // Text A … and then answer Section A, Question 1".
        let opens = COUNTED_RE.is_match(&t) || LEAD_IN_RE.is_match(&t) || INSTRUCTION_RE.is_match(&t) || t.starts_with("In ");
        opens && names_question(&t, self.head.number)
    }
}

/// What is printed for the question that follows.
#[derive(Default)]
struct Opening {
    lines: Vec<Pos>,
    titles: Vec<Pos>,
    /// Something to read, not only a heading.
    source: bool,
    /// Printed under "Part 1", "Essay 2": for each question under it.
    grouped: bool,
    named: Vec<u32>,
    /// What is asked of the answer, whichever of the alternatives it is to.
    tasks: Vec<Pos>,
    text: String,
    start: Option<(usize, f32)>,
}

/// Reads the lines after the boundary: headings and sources are kept, what
/// only instructs the candidate is not. `head` is the question that follows;
/// with `own_or`, an "OR" stands between its own parts.
fn read_opening(pages: &[LayoutPage], lines: &[Pos], head: &Head, own_or: bool) -> Opening {
    let mut out = Opening::default();
    // (what the line before was; whether a wrapped line goes on with it)
    let mut dropping = false;
    let mut listing = false;
    let mut chosen = false;
    let mut after_section = false;
    let mut section_titles: Vec<Pos> = Vec::new();
    let mut titles: Vec<Pos> = Vec::new();
    static SENDS_ON_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)[.;]\s+refer\s+to\s+the\s+(?:sources?|extracts?|case\s+study|data)\b"));
    static FIGURE_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)^\W*(?:figure|fig\.|table|map|graph|chart|photograph)\s*\d{1,2}(?:\.\d)?[a-z]?\s*[:\u{2013}\u{2014}-]\s*\w"));
    let mut captioned = false;
    let mut prev: Option<Pos> = None;
    let of_parts = rx(&format!(r"(?i)^answer\s+(?:any\s+)?(?:two|three|four)\b.*\bquestions?\s+0?{}\s*\(", head.number));
    let own_part = rx(&format!(r"(?i)\bquestions?\s+0?{}\s*\.\s*\d", head.number));
    for &x in lines {
        let line = at(pages, x);
        let t = words(pages, x);
        let wraps = prev.is_some_and(|q| {
            let before = at(pages, q);
            let ended = plain_line(&before.text).trim_end().ends_with(['.', ':', '!', '?', ')']);
            // (A line that starts small goes on with it, however widely they
            // are set: "… about 40 minutes on 12 / or 13.")
            // (So does one under a line that cannot end there: "… on page 2 OR".)
            static DANGLES_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\b(?:either|or|and|from|of|the|to|in|on)$"));
            let dangles = DANGLES_RE.is_match(plain_line(&before.text).trim_end()) && plain_line(&before.text).split_whitespace().count() >= 4;
            let room = if dangles { 2.6 } else if t.starts_with(|c: char| c.is_lowercase()) { 2.2 } else { 1.6 };
            q.0 == x.0 && !ended && line.baseline - before.baseline <= room * line.size.max(before.size)
        });
        let was = prev.replace(x);
        // (A page's number, a line's; three and more are data.)
        let number_only = t.chars().all(|c| c.is_ascii_digit() || c == ' ') && !(out.source && t.split_whitespace().count() >= 3);
        if t.is_empty() || number_only {
            prev = was;
            continue;
        }
        if is_section(line, &t) {
            // A new section: nothing before it is for this question.
            out = Opening::default();
            titles.clear();
            section_titles.clear();
            (dropping, listing, chosen, after_section) = (!BARE_SECTION_RE.is_match(&t), false, false, BARE_SECTION_RE.is_match(&t));
            continue;
        }
        if GROUP_RE.is_match(&t) {
            out = Opening { grouped: true, ..Opening::default() };
            titles.clear();
            section_titles.clear();
            (dropping, listing, after_section) = (false, false, false);
            continue;
        }
        if is_choice(pages, x, &t) {
            if own_or && EITHER_RE.is_match(&t) {
                out.lines.push(x);
            }
            (dropping, listing, after_section) = (false, false, false);
            continue;
        }
        if TOTAL_RE.is_match(&t) {
            dropping = false;
            continue;
        }
        let bullet = t.starts_with(['•', '●', '–']);
        if listing && (bullet || wraps && !is_title(pages, x, &t)) {
            continue;
        }
        listing = false;
        if dropping && wraps && !(is_title(pages, x, &t) && !was.is_some_and(|q| at(pages, q).bold_lead)) {
            listing = t.ends_with(':');
            continue;
        }
        dropping = false;
        let lower = t.to_lowercase();
        // (And so is "Answer all parts of Question 1. Refer to the source
        // material in your answers.")
        // ("Answer TWO questions from Question 3(a) OR Question 3(b) OR Question
        // 3(c)": how many of its parts this one asks for.)
        let own_choice = own_part.is_match(&t) || of_parts.is_match(&t) || names_question(&t, head.number) && SENDS_ON_RE.is_match(&t);
        let task = TASK_RE.is_match(&t) || wraps && was.is_some_and(|q| out.tasks.last() == Some(&q));
        // (What one question asks of its answer: "In your response to the
        // question that follows, you must: …".)
        let own_task = lower.starts_with("in your ") && lower.contains(" to the question that follows");
        let keeps = own_choice || own_task || task || LEAD_IN_RE.is_match(&t) && !lower.contains("to support your answer") && !lower.starts_with("you must use") || chosen && lower.starts_with("you must");
        let only_choice = !own_choice && ["answer", "choose", "do not", "please turn", "if you have answered", "each of questions", "all multiple", "instructions to"].iter().any(|w| lower.starts_with(w));
        chosen = own_choice;
        // (More of a passage that has begun is no instruction, however a line
        // of it starts.)
        let passage = out.source && out.lines.last().is_some_and(|&q| was == Some(q)) && (wraps && t.starts_with(|c: char| c.is_lowercase()) || !OF_PAPER_RE.is_match(&t));
        if !passage && INSTRUCTION_RE.is_match(&t) && (only_choice || !keeps && !names_question(&t, head.number)) {
            dropping = true;
            listing = t.ends_with(':') || lower.starts_with("instructions to");
            // A heading between the section's label and its instructions is
            // the section's title.
            if after_section {
                titles.retain(|y| !section_titles.contains(y));
                out.lines.retain(|y| !section_titles.contains(y));
                section_titles.clear();
                after_section = false;
            }
            continue;
        }
        // ("(Prescribed section: all poems up to …)" goes with its title.)
        let subtitle = titles.last().is_some_and(|&y| was == Some(y)) && (t.starts_with('(') || wraps && was.is_some_and(|q| !at(pages, q).bold_lead));
        // (Nor is the name of a figure or a table one of the question's titles:
        // "Figure 2: Rainfall deficit in England and Wales …" over the first
        // of two alternatives, Geography WJEC-England Jun 2019 C2.)
        captioned = FIGURE_RE.is_match(&t) || captioned && was.is_some() && was == out.lines.last().copied() && t.starts_with(|c: char| c.is_lowercase());
        if task {
            out.tasks.push(x);
        }
        if (is_title(pages, x, &t) || subtitle) && !keeps && !captioned {
            if after_section {
                section_titles.push(x);
            }
            titles.push(x);
        } else {
            after_section = false;
            out.source = true;
        }
        out.lines.push(x);
    }
    out.titles = titles;
    out.text = out.lines.iter().map(|&x| words(pages, x)).collect::<Vec<_>>().join("\n");
    out.named = named_questions(&out.text);
    out.start = out.lines.first().map(|&x| (x.0, at(pages, x).y0));
    out
}

/// A question asks about material printed before an earlier one: it names
/// one of its labels, or somebody or something it introduced.
fn asks_about(question: &str, opening: &Opening) -> bool {
    static GENERIC_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        rx(r"(?i)\b(?:the|these|this|both|your)\s+(?:sources?|extracts?|passages?|scenario|articles?|case\s+study|stimulus\s+material|source\s+material|information\s+(?:above|provided)|data\s+(?:above|provided))\b|\b(?:sources?|extracts?)\s+provided\b")
    });
    static ACTOR_RE: LazyLock<regex::Regex> =
        LazyLock::new(|| rx(r"(?i)\b(?:the|this|these)\s+(psychologists?|researchers?|students?|teachers?|experiment|participants?|investigation|survey|interview(?:er)?s?|company|business|farmer|scientists?)(?:’s|'s|\b)"));
    static NAME_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"\b[A-Z][a-z]{2,}\b"));
    let named = labels(question);
    let printed = labels(&opening.text);
    if named.iter().any(|l| printed.contains(l)) {
        return true;
    }
    if named.is_empty() && GENERIC_RE.is_match(question) {
        return true;
    }
    let lower = opening.text.to_lowercase();
    let introduced = |w: &str| {
        let w = w.to_lowercase();
        let stem = w.trim_end_matches('s').to_string();
        lower.contains(&format!("a {stem}")) || lower.contains(&format!("an {stem}")) || lower.contains(&format!("{stem}s"))
    };
    // "Suggest one way randomisation could have been used in this experiment":
    // the one described over the question before it, by whatever name.
    static STUDY_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\bthis\s+(?:experiment|study|investigation|research|survey|observation|trial)\b"));
    static STUDIED_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\b(?:experiment|study|studied|investigat(?:ion|ed|ing)|research|survey|observation|trial)\b"));
    // (Not where the question describes one of its own.)
    static OWN_STUDY_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\b(?:researche(?:r|rs|d)|psychologists?|scientists?|participants?|volunteers|hypothesis|wanted\s+to\s+(?:know|find|see|test)|tested|compared|measured|recorded)\b"));
    let own = |before: &str| STUDIED_RE.is_match(before) || OWN_STUDY_RE.is_match(before);
    if STUDY_RE.find(question).is_some_and(|m| !own(&question[..m.start()])) && STUDIED_RE.is_match(&opening.text) {
        return true;
    }
    if ACTOR_RE.captures_iter(question).any(|c| introduced(&c[1])) {
        return true;
    }
    // A person: a name that opens no sentence, in both, never printed in the
    // question's first word alone.
    let names = |t: &str| -> HashSet<String> {
        NAME_RE
            .find_iter(t)
            .filter(|m| {
                let before = t[..m.start()].trim_end();
                !before.is_empty() && !before.ends_with(['.', '?', '!', ':', '\n', '‘', '“', '•'])
            })
            .map(|m| m.as_str().to_string())
            .collect()
    };
    let people = |t: &str| -> HashSet<String> {
        // One who acts: "Yana eats", "Charlie informs Ben".
        static ACTS_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"\b([A-Z][a-z]{2,})\s+(?:is|was|has|had|and\s+[A-Z][a-z]+|[a-z]{3,}s|[a-z]{3,}ed)\b"));
        ACTS_RE.captures_iter(t).map(|c| c[1].to_string()).filter(|w| !matches!(w.as_str(), "The" | "This" | "That" | "These" | "Those" | "Some" | "There" | "They" | "What" | "Which" | "Each" | "Many" | "Most" | "One" | "Its" | "His" | "Her" | "She" | "When" | "Where" | "After" | "Before")).collect()
    };
    let cast = people(&opening.text);
    names(question).iter().any(|w| cast.contains(w))
}

/// Gives each question what is printed for it before its number. `stopped`
/// holds the questions whose lines the map has already divided (a reference
/// table, a lead-in); `skip` the lines of no question.
pub(crate) fn assign(pages: &[LayoutPage], heads: &[Head], map: &mut LayoutMap, stopped: &HashSet<u32>, skip: &dyn Fn(usize, usize) -> bool) {
    let mut in_force: Option<(Opening, AheadWindow)> = None;
    // Questions after the one a source is printed above, and whether each
    // asks about it: it is given to all of them up to the last that does.
    let mut waiting: Vec<(u32, bool)> = Vec::new();
    // The questions a heading counts out ("Preguntas 15 a 20").
    let mut groups: Vec<Vec<u32>> = Vec::new();
    fn hand_out(map: &mut LayoutMap, waiting: &mut Vec<(u32, bool)>, source: &Option<(Opening, AheadWindow)>) {
        let asked = waiting.iter().rposition(|w| w.1).map_or(0, |i| i + 1);
        if let Some((o, window)) = source {
            for &(number, _) in &waiting[..asked] {
                if let Some(q) = map.questions.iter_mut().find(|q| q.number == number && q.ahead.is_none()) {
                    q.open_with(&o.lines);
                    q.ahead = Some(*window);
                }
            }
        }
        waiting.clear();
    }
    for (k, head) in heads.iter().enumerate() {
        // Every line from the question before (its first row left out) to
        // this one; before the first, from the paper's first inside page.
        let (mut p, mut l) = if k == 0 { (1, 0) } else { (heads[k - 1].page, heads[k - 1].opens) };
        let mut lines = Vec::new();
        while (p, l) < (head.page, head.opens) {
            if l >= pages[p].lines.len() {
                (p, l) = (p + 1, 0);
                continue;
            }
            if !skip(p, l) && !at(pages, (p, l)).text.trim().is_empty() {
                lines.push((p, l));
            }
            l += 1;
        }
        let first = if k == 0 { String::new() } else { words(pages, (heads[k - 1].page, heads[k - 1].opens)) };
        let next = map.questions.iter().find(|q| q.number == head.number);
        let asked_next = next.map(|q| labels(&q.lines.iter().map(|&x| words(pages, x)).collect::<Vec<_>>().join("\n"))).unwrap_or_default();
        let gap = Gap { pages, lines, head, first, asked_next };
        let start = if k == 0 { front_matter(&gap) } else if stopped.contains(&heads[k - 1].number) { None } else { gap.boundary() };
        let own_or = map.questions.iter().find(|q| q.number == head.number).is_some_and(|q| offers_parts(pages, q));
        let after = &gap.lines[start.unwrap_or(gap.lines.len())..];
        let opening = read_opening(pages, after, head, own_or);
        let new_section = after.iter().any(|&x| {
            let t = words(pages, x);
            is_section(at(pages, x), &t) || GROUP_RE.is_match(&t)
        });
        let only_or = !new_section && !after.is_empty() && after.iter().all(|&x| is_choice(pages, x, &words(pages, x)));
        // A missed question among the lines (an allocation, a lettered part
        // that no lead-in announces): they are nobody's opening. They stay
        // where they were read, on the question before: a line on the wrong
        // card can be seen, one on none cannot.
        let led = opening.lines.first().is_some_and(|&x| LEAD_IN_RE.is_match(&words(pages, x)) || names_question(&words(pages, x), head.number));
        let missed = opening.lines.iter().any(|&x| {
            let t = words(pages, x);
            MARK_END_RE.is_match(&t) || !led && PART_RE.is_match(&t)
        });
        if let Some(q) = map.questions.iter_mut().find(|q| missed && k > 0 && q.number == heads[k - 1].number) {
            q.holds_missed = true;
            // (A section's heading had ended it before them.)
            let lost: Vec<Pos> = opening.lines.iter().copied().filter(|x| !q.lines.contains(x)).collect();
            if let Some(last) = lost.last() {
                q.end_page = q.end_page.max(last.0);
                q.end_y = (q.end_page == head.page).then_some(head.top);
                q.lines.extend(lost);
            }
        }
        if k > 0 && !missed {
            if let (Some(s), Some(q)) = (start, map.questions.iter_mut().find(|q| q.number == heads[k - 1].number)) {
                close(pages, q, gap.lines[s]);
            }
        }
        if new_section {
            hand_out(map, &mut waiting, &in_force);
            in_force = None;
        }
        let Some(q) = map.questions.iter_mut().find(|q| q.number == head.number) else { continue };
        if opening.named.len() >= 2 && opening.named.contains(&head.number) {
            groups.push(opening.named.clone());
        }
        if !missed && !opening.lines.is_empty() {
            let (page, y) = opening.start.unwrap_or((head.page, head.top));
            let window = AheadWindow { start_page: page, start_y: y, end_page: head.page, end_y: head.top, appended: false, whole: None, asked: None };
            q.start_page = page;
            q.start_y = y;
            // (Only what it asks of its answer, "You should use the same
            // product you chose for Question 5", under a choice printed for
            // both: that is of this question too.)
            let only_tasks = opening.lines.iter().all(|x| opening.tasks.contains(x));
            if let Some((o, over)) = in_force.as_ref().filter(|(o, _)| only_tasks && o.source && o.named.contains(&head.number)) {
                q.open_with(&[&o.lines[..], &opening.lines[..]].concat());
                q.ahead = Some(*over);
                continue;
            }
            // (What each of the alternatives is to hold is said over the first.)
            let shared = in_force.as_ref().filter(|_| opening.tasks.is_empty() && after.iter().any(|&x| is_choice(pages, x, &words(pages, x)))).map(|(o, _)| o.tasks.clone()).unwrap_or_default();
            let opening = Opening { tasks: if opening.tasks.is_empty() { shared.clone() } else { opening.tasks }, ..opening };
            q.open_with(&[&shared[..], &opening.lines[..]].concat());
            let figures = (page..=head.page).any(|p| pages[p].figures.iter().any(|f| window.contains(p, (f[1] + f[3]) * 0.5)));
            let grouped = opening.grouped || shared.is_empty() && !opening.tasks.is_empty() || ONE_OF_RE.is_match(&opening.text);
            let opening = Opening { source: opening.source || figures, grouped, ..opening };
            // ("Text A" over questions 1 to 3, "Text B" over 4 and 5: the
            // texts are in a booklet, and each label is for its own group.)
            let bare = |o: &Opening| o.lines.last().is_some_and(|&x| BARE_LABEL_RE.is_match(&words(pages, x)));
            if !opening.source && bare(&opening) && in_force.as_ref().is_some_and(|(o, _)| bare(o)) {
                hand_out(map, &mut waiting, &in_force);
                in_force = Some((Opening { source: true, grouped: true, ..opening }, window));
            } else if opening.source || in_force.is_none() {
                hand_out(map, &mut waiting, &in_force);
                in_force = Some((opening, window));
            } else if let Some((o, _)) = in_force.as_mut() {
                (o.titles, o.grouped) = (opening.titles, false);
            }
            continue;
        }
        let Some((o, _)) = in_force.as_ref().filter(|_| q.ahead.is_none()) else { continue };
        let own: String = q.lines.iter().map(|&x| words(pages, x)).collect::<Vec<_>>().join("\n");
        let asks = o.source && (o.grouped || o.named.contains(&q.number) || asks_about(&own, o));
        if !asks && only_or && !(o.titles.is_empty() && o.tasks.is_empty()) {
            q.open_with(&[&o.tasks[..], &o.titles[..]].concat());
        } else if o.source {
            waiting.push((q.number, asks));
        }
    }
    hand_out(map, &mut waiting, &in_force);
    drop_group_totals(pages, map);
    for group in groups {
        share_choices(pages, map, &group);
    }
}

/// A list of lettered endings or answers printed once, under the last of the
/// questions that choose from it ("Preguntas 15 a 20", then A to H): each of
/// them needs it.
fn share_choices(pages: &[LayoutPage], map: &mut LayoutMap, group: &[u32]) {
    let lettered = |q: &LayoutQuestion, from: usize| -> Vec<usize> { (from..q.lines.len()).filter(|&i| OPTION_RE.is_match(&words(pages, q.lines[i]))).collect() };
    let Some(last) = group.iter().max().and_then(|n| map.questions.iter().find(|q| q.number == *n)) else { return };
    let marked = |q: &LayoutQuestion| q.lines.iter().rposition(|&x| MARK_END_RE.is_match(&words(pages, x)));
    let Some(from) = marked(last).map(|m| m + 1) else { return };
    let options = lettered(last, from);
    let in_turn = options.iter().enumerate().all(|(i, &k)| words(pages, last.lines[k]).trim_start_matches('(').starts_with((b'A' + i.min(25) as u8) as char));
    if options.len() < 3 || options.first() != Some(&from) || !in_turn || !lettered(last, 0).iter().all(|k| *k >= from) {
        return;
    }
    let pool = last.lines[from..].to_vec();
    let others: Vec<u32> = group.iter().copied().filter(|n| *n != last.number).collect();
    let bare = others.iter().all(|n| map.questions.iter().any(|q| q.number == *n && marked(q).is_some() && lettered(q, 0).is_empty()));
    if bare {
        for q in map.questions.iter_mut().filter(|q| others.contains(&q.number)) {
            q.lines.extend(&pool);
        }
    }
}

/// The line on which the candidate says which alternative is answered.
const CHOSEN: &str = r"(?i)^(?:(?:please\s+)?write\s+(?:your|the)\s+chosen\s+question\s+number\s+(?:here|in\s+the\s+box)|escribe\s+el\s+n[úu]mero\s+de\s+la\s+(?:tarea|pregunta)\s+(?:que\s+has\s+)?elegid[oa]\s+aqu[íi])\s*\(([\d\s,o]+)\)";

/// Marks printed for a question away from it: one total after the writing
/// space for whichever alternative is answered ("Please write your chosen
/// question number here (2, 3, 4, 5)" … "[Total: 40]"), and a front page that
/// says what each question is worth, in a paper whose questions print none.
pub(crate) fn share_marks(pages: &[LayoutPage], map: &mut LayoutMap) {
    static CHOSEN_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(CHOSEN));
    static MARKS_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(&[r"(?i)\[\s*(?:", TOTAL_WORD, r"\s*:?\s*)?\d{1,3}(?:\s*marks?)?\s*\]|\(\s*\d{1,2}(?:\s*marks?)?\s*\)\s*$|\btotal\s+for\s+question|\d\s*marks?\b"].concat()));
    static TOTAL_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(&[r"(?i)^\[\s*", TOTAL_WORD, r"\s*:?\s*\d{1,3}(?:\s*marks?)?\s*\]$"].concat()));
    let text = |&(p, l): &Pos| plain_line(&pages[p].lines[l].text);
    // (What an instruction over the alternatives says of their marks,
    // "Up to 16 marks are available for the content", is no allocation.)
    let unmarked = |q: &LayoutQuestion| !q.lines.iter().any(|x| MARKS_RE.is_match(&text(x)) && !TASK_RE.is_match(&text(x)));
    let mut shared: Vec<(Vec<u32>, Pos)> = Vec::new();
    for q in &map.questions {
        let named = pages[q.start_page..=q.end_page].iter().flat_map(|p| p.lines.iter().chain(&p.furniture)).find_map(|l| CHOSEN_RE.captures(&plain_line(&l.text)).map(|c| c[1].to_string()));
        let Some(named) = named else { continue };
        let named: Vec<u32> = named.split([',', 'o']).filter_map(|n| n.trim().parse().ok()).collect();
        if let (true, Some(&total)) = (named.contains(&q.number), q.lines.iter().find(|x| TOTAL_RE.is_match(&text(x)))) {
            shared.push((named, total));
        }
    }
    for (named, total) in shared {
        for q in map.questions.iter_mut().filter(|q| named.contains(&q.number)) {
            if unmarked(q) {
                q.lines.push(total);
            }
        }
    }
    // The front page's arithmetic.
    let Some(first) = map.questions.first().map(|q| q.start_page) else { return };
    if first == 0 || !map.questions.iter().all(unmarked) {
        return;
    }
    static PAPER_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\btotal\s+(?:number\s+of\s+)?marks?\s+for\s+this\s+paper\s+is\s+(\d{1,3})\b"));
    static EQUAL_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\bquestions\s+(?:in\s+this\s+paper\s+)?(?:are\s+worth|carry)\s+equal\s+marks\b"));
    static COUNT_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\banswer\s+(one|two|three|four|five|six|\d)\s+questions\s+in\s+total\b"));
    static EACH_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\beach\s+question\s+(?:is\s+worth|carries)\s+(\d{1,3})\s+marks\b"));
    let cover: String = pages[..first].iter().flat_map(|p| &p.lines).map(|l| plain_line(&l.text)).collect::<Vec<_>>().join(" ");
    let number = |s: &str| ["one", "two", "three", "four", "five", "six"].iter().position(|w| s.eq_ignore_ascii_case(w)).map(|k| k as u32 + 1).or_else(|| s.parse().ok());
    let each = EACH_RE.captures(&cover).and_then(|c| c[1].parse().ok()).or_else(|| {
        let total: u32 = PAPER_RE.captures(&cover)?[1].parse().ok()?;
        let count = number(&COUNT_RE.captures(&cover)?[1])?;
        (EQUAL_RE.is_match(&cover) && count > 0 && total % count == 0).then(|| total / count)
    });
    for q in &mut map.questions {
        q.worth = each;
    }
}

/// "Read the extract on the opposite page" sends to the page that follows,
/// which another question's text can come before ("Answer 1 1 and either 1 2
/// or 1 3", the extract after all three): the page belongs to the question
/// that asks for it.
pub(crate) fn give_facing_pages(pages: &[LayoutPage], map: &mut LayoutMap) {
    static FACING_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\b(?:extract|poem|passage|text|source)s?\b.*\bon\s+the\s+(?:opposite|facing)\s+page\b"));
    // Where the page is the end of the question that asks, its first part is
    // about the extract and its second is not: the extract goes with the first
    // ("6 1 Read the extract on the opposite page. Then answer the following
    // question:", WJEC English Literature Jun 2022).
    for q in &mut map.questions {
        let Some(i) = q.lines.iter().position(|&x| FACING_RE.is_match(&words(pages, x)) && words(pages, x).ends_with(':')) else { continue };
        let from = q.lines[i].0;
        let Some(over) = q.lines.iter().position(|x| x.0 == from + 1) else { continue };
        let own_end = q.reference_from.is_none() && q.inset.is_none() && q.end_page == from + 1 && over > i + 1 && q.lines[over..].iter().all(|x| x.0 == from + 1);
        let asks = |&x: &Pos| MARK_END_RE.is_match(&words(pages, x));
        if !own_end || q.lines[i + 1..over].iter().filter(|x| asks(x)).count() < 2 || q.lines[over..].iter().any(asks) || !pages[from].figures.is_empty() || !pages[from + 1].figures.is_empty() {
            continue;
        }
        let extract = q.lines.split_off(over);
        q.inset = Some((i + 1, i + 1 + extract.len()));
        q.lines.splice(i + 1..i + 1, extract);
    }
    for k in 0..map.questions.len() {
        let q = &map.questions[k];
        let Some(from) = q.lines.iter().find(|&&x| FACING_RE.is_match(&words(pages, x))).map(|x| x.0) else { continue };
        let page = from + 1;
        // (Its last question ran on over the page.)
        let Some(o) = (k + 1..map.questions.len()).find(|&o| map.questions[o].start_page == from && map.questions[o].end_page == page && map.questions[o].attached.is_empty() && map.questions[o].ahead.is_none()) else { continue };
        if q.end_page != from || q.reference_from.is_some() || map.questions.iter().any(|n| n.start_page == page) {
            continue;
        }
        let taken: Vec<Pos> = map.questions[o].lines.iter().copied().filter(|x| x.0 == page).collect();
        let last = &mut map.questions[o];
        last.lines.retain(|x| x.0 != page);
        (last.end_page, last.end_y) = (from, None);
        let q = &mut map.questions[k];
        q.reference_from = Some(q.lines.len());
        q.lines.extend(taken);
        q.attached.push(AheadWindow { start_page: page, start_y: 0.0, end_page: page, end_y: pages[page].height, appended: true, whole: None, asked: None });
    }
}

/// "Using the transcripts presented in Section A as stimulus" (WJEC English
/// Language Unit 4): the texts printed after that section's one question are
/// of this question too.
pub(crate) fn give_section_sources(pages: &[LayoutPage], map: &mut LayoutMap) {
    static SENT_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)\b(?:texts?|transcripts?|extracts?|passages?|sources?)\s+(?:(?:presented|printed|given|used|provided|found)\s+)?in\s+section\s+([a-h])\b"));
    static LETTER_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)^section\s+([a-h])\b"));
    let mut sections: Vec<(usize, f32, String)> = Vec::new();
    for (p, page) in pages.iter().enumerate() {
        for l in page.lines.iter().filter(|l| is_section(l, &plain_line(&l.text))) {
            sections.extend(LETTER_RE.captures(&plain_line(&l.text)).map(|c| (p, l.y0, c[1].to_uppercase())));
        }
    }
    for k in 1..map.questions.len() {
        let q = &map.questions[k];
        let sent = q.lines.iter().find_map(|&x| SENT_RE.captures(&words(pages, x)).map(|c| c[1].to_uppercase()));
        let Some(letter) = sent.filter(|_| q.attached.is_empty() && q.reference_from.is_none()) else { continue };
        let of = |n: &LayoutQuestion| sections.iter().filter(|(p, y, _)| (*p, *y) <= (n.start_page, n.start_y)).last().is_some_and(|s| s.2 == letter);
        let mut there = map.questions[..k].iter().filter(|n| of(n));
        let (Some(source), None) = (there.next(), there.next()) else { continue };
        // (A transcript's pauses are printed "(2)": an allocation in square
        // brackets is one for certain.)
        let last = |tag: &dyn Fn(&str) -> bool| source.lines.iter().rposition(|&x| tag(&words(pages, x)));
        let after = last(&|t| t.ends_with(']') && MARK_END_RE.is_match(t)).or_else(|| last(&|t| MARK_END_RE.is_match(t))).map_or(source.lines.len(), |m| m + 1);
        let texts = source.lines[after..].to_vec();
        let (Some(&first), Some(&last)) = (texts.first(), texts.last()) else { continue };
        if texts.len() < 5 || !texts.windows(2).all(|w| w[0] < w[1]) || !texts.iter().any(|&x| heads_source(at(pages, x)).is_some()) {
            continue;
        }
        let q = &mut map.questions[k];
        q.reference_from = Some(q.lines.len());
        q.lines.extend(texts);
        q.attached.push(AheadWindow { start_page: first.0, start_y: at(pages, first).y0, end_page: last.0, end_y: at(pages, last).y1 + 2.0, appended: true, whole: None, asked: None });
    }
}

/// A source booklet bound in after the questions (Edexcel's History, Politics
/// and Geography): each question gets the pages that print the sources it
/// names, or that name it. `from` is the first page after the paper's end.
pub(crate) fn attach_booklet(pages: &[LayoutPage], map: &mut LayoutMap, from: usize) {
    static BOOKLET_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)(?:sources?|resources?|interpretations?|extracts?|data|case\s*stud(?:y|ies))[\s/&]*(?:interpretations?|materials?)?\s*(?:booklet|insert)"));
    static CREDITS_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"(?i)^(?:acknowledgements?|sources?\s+(?:taken|adapted)(?:\s*(?:/|and|or)\s*(?:taken|adapted))?\s+from\s*(?::.*)?$|source\s+information\b|copyright\s+information\b|every\s+effort\s+has\s+been\s+made\b)"));
    let says_booklet = |p: &LayoutPage| p.lines.iter().chain(&p.furniture).any(|l| BOOKLET_RE.is_match(&plain_line(&l.text)));
    if from >= pages.len() || !pages[from..].iter().any(says_booklet) {
        return;
    }
    // What each page prints: its lines, up to the credits, and the labels
    // that head or caption its sources. A page with none goes on with the
    // one before.
    struct Sheet {
        page: usize,
        lines: Vec<Pos>,
        end: f32,
        labels: HashSet<String>,
        questions: Vec<u32>,
        whole: Option<[f32; 4]>,
    }
    let mut sheets: Vec<Sheet> = Vec::new();
    for (p, page) in pages.iter().enumerate().skip(from) {
        let own: Vec<usize> = (0..page.lines.len()).filter(|&l| page.lines[l].furniture.is_none() && !page.lines[l].text.trim().is_empty()).collect();
        let credits = own.iter().copied().find(|&l| CREDITS_RE.is_match(&plain_line(&page.lines[l].text)));
        let own: Vec<usize> = own.into_iter().filter(|&l| credits.map_or(true, |c| page.lines[l].y0 < page.lines[c].y0)).collect();
        let text = |l: usize| plain_line(&page.lines[l].text);
        let cover = says_booklet(page) && !own.iter().any(|&l| heads_source(&page.lines[l]).is_some());
        let contents = own.iter().any(|&l| text(l).eq_ignore_ascii_case("contents"));
        if own.is_empty() && page.figures.is_empty() || cover || contents {
            continue;
        }
        let relates = |t: &str| LEAD_IN_RE.is_match(t) || t.to_lowercase().starts_with("the following resource") || t.to_lowercase().starts_with("sources/interpretations for use");
        let named: Vec<u32> = own.iter().filter(|&&l| relates(&text(l))).flat_map(|&l| named_questions(&text(l))).collect();
        // (A caption printed sideways, with its chart, is one too.)
        let turned = page.turned_lines.iter().filter_map(|t| source_heading(t, false));
        let labels: HashSet<String> = own.iter().filter_map(|&l| heads_source(&page.lines[l])).chain(turned).collect();
        let lines: Vec<Pos> = own.iter().filter(|&&l| !relates(&text(l)) && !is_section(&page.lines[l], &text(l))).map(|&l| (p, l)).collect();
        let (labels, questions) = match sheets.last() {
            Some(s) if labels.is_empty() && named.is_empty() && s.page + 1 == p => (s.labels.clone(), s.questions.clone()),
            _ => (labels, named),
        };
        let end = credits.map_or(page.height, |c| page.lines[c].y0);
        // A page of pictures with little to read (a map and its key, a set
        // of photographs), or with signs no font names, is shown as it is.
        let prose = lines.iter().filter(|&&x| words(pages, x).split_whitespace().count() >= 7).count();
        let unread = lines.iter().any(|&x| at(pages, x).text.contains(['\u{FFFD}', '\u{FFFC}']));
        let whole = (!page.figures.is_empty() && (prose < 8 || page.figures.len() >= 3 || unread)).then(|| {
            let top = own.iter().map(|&l| &page.lines[l]).filter(|l| relates(&plain_line(&l.text)) || is_section(l, &plain_line(&l.text))).map(|l| l.y1).filter(|y| *y < 0.2 * page.height).fold(0.0, f32::max);
            // (With the names that belong to its drawings, turned ones too.)
            let names = page.furniture.iter().filter(|l| l.furniture == Some(FurnitureKind::Figure) || l.furniture == Some(FurnitureKind::Rotated) && l.x0 > 0.06 * page.width && l.x1 < 0.94 * page.width);
            let runs = page.runs.iter().filter(|t| t.furniture.is_none() || t.furniture == Some(FurnitureKind::Figure)).map(|t| t.rect);
            let foot = page.furniture.iter().filter(|l| matches!(l.furniture, Some(FurnitureKind::Footer | FurnitureKind::Navigation)) && l.y0 > 0.85 * page.height).map(|l| l.y0 - 3.0).fold(end, f32::min);
            let boxes = lines.iter().map(|&x| at(pages, x)).chain(names).map(|l| [l.x0, l.y0, l.x1, l.y1]).chain(runs).chain(page.figures.iter().copied()).filter(|b| b[3] > top && b[1] < foot);
            let u = boxes.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |u, b| crate::layout::both_boxes(u, b));
            [(u[0] - 6.0).max(0.0), (u[1] - 6.0).max(top + 1.0), (u[2] + 6.0).min(page.width), (u[3] + 6.0).min(foot)]
        });
        let lines = if whole.is_some() { Vec::new() } else { lines };
        sheets.push(Sheet { page: p, lines, end, labels, questions, whole });
    }
    for q in map.questions.iter_mut().filter(|q| q.end_page < from && q.attached.is_empty() && q.reference_from.is_none()) {
        // (A source printed in the question itself is there already.)
        let printed: HashSet<String> = q.lines.iter().filter_map(|&x| heads_source(at(pages, x))).collect();
        let named: HashSet<String> = q.lines.iter().flat_map(|&x| named_sources(&words(pages, x))).filter(|l| !printed.contains(l)).collect();
        let wanted: Vec<&Sheet> = sheets.iter().filter(|s| s.labels.iter().any(|l| named.contains(l)) || s.labels.is_empty() && s.questions.contains(&q.number)).collect();
        if wanted.is_empty() {
            continue;
        }
        if let Some(total) = q.lines.iter().position(|&x| TOTAL_RE.is_match(&words(pages, x))) {
            q.lines.truncate(total + 1);
        }
        let own = q.lines.len();
        q.reference_from = Some(own);
        for s in wanted {
            q.lines.extend(&s.lines);
            q.attached.push(AheadWindow { start_page: s.page, start_y: 0.0, end_page: s.page, end_y: s.end, appended: true, whole: s.whole, asked: q.lines[..own].iter().copied().find(|&x| named_sources(&words(pages, x)).iter().any(|l| s.labels.contains(l) && !printed.contains(l))) });
        }
    }
}

/// The label a line sets over or under a source: "Source B: From …",
/// "Figure 3a", "Source 1 (a)". A sentence about one is none.
fn heads_source(line: &LayoutLine) -> Option<String> {
    source_heading(&plain_line(&line.text), line.bold_lead)
}

fn source_heading(t: &str, bold: bool) -> Option<String> {
    let c = SOURCE_NAME_RE.captures(t.trim())?;
    let whole = c.get(0)?;
    if whole.start() != 0 {
        return None;
    }
    let rest = t.trim()[whole.end()..].trim_start();
    (rest.is_empty() || rest.starts_with([':', '–', '−', '-']) || bold && !rest.starts_with(|x: char| x.is_lowercase())).then(|| source_key(&c[1], &c[2], c.get(3).map_or("", |m| m.as_str())))
}

static SOURCE_NAME_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"\b((?i:source|extract|text|figure|fig|table|item|passage|interpretation|resource))s?\.?\s+([A-Z]|\d{1,2})\s*(\([a-z]\)|[a-z])?(?:\b|$|[\s:,.;)])"));

fn source_key(kind: &str, name: &str, part: &str) -> String {
    let kind = kind.to_lowercase();
    format!("{} {}{}", if kind == "fig" { "figure" } else { &kind }, name, part.trim_matches(['(', ')']))
}

/// The sources a line names, ranges and lists too: "Sources B and C",
/// "Figures 1a and 1b", "Source 1(a)".
fn named_sources(t: &str) -> Vec<String> {
    static MORE_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"^\s*(,|and|or|to|–|-|&)\s*([A-Z]|\d{1,2})\s*(\([a-z]\)|[a-z])?(?:\b|$|[\s:,.;)])"));
    let mut out = Vec::new();
    for c in SOURCE_NAME_RE.captures_iter(t) {
        let (kind, mut last) = (c[1].to_string(), c[2].to_string());
        out.push(source_key(&kind, &last, c.get(3).map_or("", |m| m.as_str())));
        let mut end = c.get(3).or(c.get(2)).map_or(0, |m| m.end());
        while let Some(m) = MORE_RE.captures(&t[end..]) {
            let next = m[2].to_string();
            if matches!(&m[1], "to" | "–" | "-") && last.len() == 1 && next.len() == 1 && last < next {
                out.extend((last.as_bytes()[0] + 1..next.as_bytes()[0]).map(|b| source_key(&kind, &(b as char).to_string(), "")));
            }
            out.push(source_key(&kind, &next, m.get(3).map_or("", |x| x.as_str())));
            end += m.get(3).or(m.get(2)).map_or(1, |x| x.end());
            last = next;
        }
    }
    out
}

/// CIE's language papers print one "[Total: 6]" under a group of questions.
/// It is no question's own total when the group's allocations add up to it;
/// a total that fits neither stays with its question, whose own sum then
/// shows that something is missing.
fn drop_group_totals(pages: &[LayoutPage], map: &mut LayoutMap) {
    static BRACKET_TOTAL_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(&[r"(?i)^\[\s*", TOTAL_WORD, r"\s*:\s*(\d{1,3})\s*(?:marks?)?\s*\]$"].concat()));
    static ALLOCATION_RE: LazyLock<regex::Regex> = LazyLock::new(|| rx(r"\[\s*(\d{1,2})\s*\]\s*$"));
    let mut group = 0;
    let mut members = 0;
    for q in &mut map.questions {
        let texts: Vec<String> = q.lines.iter().map(|&x| words(pages, x)).collect();
        let own: u32 = texts.iter().filter_map(|t| ALLOCATION_RE.captures(t)?[1].parse::<u32>().ok()).sum();
        group += own;
        members += 1;
        let Some((k, total)) = texts.iter().enumerate().rev().find_map(|(k, t)| Some((k, BRACKET_TOTAL_RE.captures(t)?[1].parse::<u32>().ok()?))) else { continue };
        if members > 1 && own != total && group == total {
            // (What follows it, "There will now be six minutes for you to copy
            // your answers …", is about the paper.)
            let kept = q.reference_from.map_or(q.lines.len(), |r| r.max(k + 1));
            q.lines.drain(k..kept);
            q.reference_from = q.reference_from.map(|r| if r > k { k } else { r });
        }
        (group, members) = (0, 0);
    }
}

/// "OR" stands between two parts of the question itself ("0 2 . 1 … OR
/// 0 2 . 2", "(a) … OR (b)"): the choice is the card's own.
fn offers_parts(pages: &[LayoutPage], q: &LayoutQuestion) -> bool {
    let own = rx(&format!(r"^0?\s*{}\s*\.\s*\d", q.number.to_string().chars().map(String::from).collect::<Vec<_>>().join(r"\s*")));
    q.lines.windows(2).any(|w| {
        let next = words(pages, w[1]);
        OR_RE.is_match(&words(pages, w[0])) && (own.is_match(&next) || PART_RE.is_match(&next))
    })
}

/// A question ends above `x`, the first line printed for the next.
fn close(pages: &[LayoutPage], q: &mut LayoutQuestion, x: Pos) {
    q.lines.retain(|&y| y < x || y.0 > x.0 && q.reference_from.is_some());
    let last = q.lines.iter().map(|y| y.0).max().unwrap_or(q.start_page);
    q.end_page = last.max(q.start_page);
    q.end_y = (x.0 == q.end_page).then(|| at(pages, x).y0);
}

/// Where the first question's own material starts: under the last section
/// heading before it, or at a lead-in or a labelled source. A formula sheet,
/// a contents list or a page of instructions is none.
fn front_matter(gap: &Gap) -> Option<usize> {
    static OPENS_RE: LazyLock<regex::Regex> =
        LazyLock::new(|| rx(r"(?i)^(?:scenario|(?:source|extract|text|figure|item|passage)\s+(?:[A-Z]|\d{1,2})\b)"));
    let n = gap.lines.len();
    (0..n)
        .rev()
        .find(|&i| is_section(gap.line(i), &gap.t(i)))
        .or_else(|| {
            let mut i = (0..n).find(|&i| LEAD_IN_RE.is_match(&gap.t(i)) || OPENS_RE.is_match(gap.t(i).trim_start_matches(|c: char| !c.is_alphanumeric())) || gap.names_next(i))?;
            // (With what it is headed by: "DID THE SECOND MOROCCAN CRISIS COME
            // CLOSE TO CAUSING A WAR?", History CIE Nov 2023 P2.)
            while i > 0 && gap.same_page(i - 1, i) && is_title(gap.pages, gap.lines[i - 1], &gap.t(i - 1)) {
                i -= 1;
            }
            Some(i)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AQA Psychology Jun 2023 P1 Q5: "this experiment" is the one described
    /// over the question before, unless the question tells of its own.
    #[test]
    fn a_question_about_this_experiment_is_about_the_one_described() {
        let described = Opening { text: "Two groups of participants took part in a memory experiment.".into(), ..Opening::default() };
        assert!(asks_about("Identify the experimental design used in this experiment.", &described));
        assert!(!asks_about("A survey asked 40 people. Name one problem of this survey.", &described));
        assert!(!asks_about("Identify one use of a pilot study.", &described));
        assert!(!asks_about("A doctor wanted to know whether caffeine improves recall. Identify the independent variable in this experiment.", &described));
        let other = Opening { text: "The council built a new library.".into(), ..Opening::default() };
        assert!(!asks_about("Identify the experimental design used in this experiment.", &other));
    }
}
