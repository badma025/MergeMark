//! The last touch to a card's text, once every check is done: room is left
//! where the paper leaves it, a star the paper prints is no bullet, a number
//! below nought keeps its sign, and a part has the label the paper gives it. No
//! word of the question is added. What is taken away is of the paper and not of
//! the question: the "And" before a choice whose other half is on another card
//! (`AND_RE`), the choice of questions a whole section offers (`CHOICE_RE`), and
//! the star beside the question's own number.

use regex::Regex;
use std::sync::LazyLock;

use crate::layout::{plain_line, LayoutPage, LayoutQuestion};

/// A line that closes with a question's or a part's allocation.
static TAGGED_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*\*\[[^\]\n]*\bmarks?\]\*\*$").unwrap());

/// What stands with the allocation above it: the answers to choose from, more
/// marks, or a table, which has room already.
static WITH_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:- \[MCQ|\[\+|\*\*\[|\||$)").unwrap());

/// A star at the head of a line: that of a part ("*(b)"), whose quality of
/// writing is assessed, or of a note.
static STAR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\\?\* *(?:(\() ?([a-z]\))| )").unwrap());

/// "And either" opens the second of two choices of a paper; on a card of its
/// own there is nothing before it (Edexcel Politics Oct 2020 Q2).
static AND_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\**)(?:AND|And)(\**)\s+(\**)((?:EITHER|Either)\b)").unwrap());

/// The choice of questions a paper offers over a section, in the paragraph
/// that says how to answer each: "Respond to TWO questions. Choose two
/// questions from section B OR … Write between 300-350 words in German."
/// (Edexcel German Oct 2020 P2). (A sentence that says more than how many to
/// answer and from where, "using TWO of the texts you have studied", stays.)
static CHOICE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\**)(?:(?:Respond to|Answer|Attempt|Choose) (?:one|ONE|two|TWO|three|THREE) questions?(?:,? (?:(?:from|in) (?:[Ss]ection|SECTION) [A-Z]|or|OR|and|AND|either|EITHER|(?:one|ONE|two|TWO|three|THREE) questions?))*\. +)+(\p{Lu})").unwrap());

/// A picture's caption on a line of its own ("Fig. 4.2"), or the name of a
/// source ("**Extract C**"): what a paper leaves room around.
static CAPTION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\**(?:Fig\.|Figure|FIGURE) ?\d+(?:\.\d+)?[A-Za-z]?\**$").unwrap());
static SOURCE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\*\*(?:Extract|EXTRACT|Source|SOURCE|Item|ITEM|Text|TEXT) (?:[A-Z]|\d{1,2})\*\*(?:\s|$)").unwrap());

/// A table's cell that is a number below nought, set apart from its sign
/// ("− 1.0", Edexcel Physics Jun 2020 P1 Q10).
static BELOW_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\| *[–−-] +(\d+(?:\.\d+)?) *(\||$)").unwrap());

/// The labels a paper numbers a question's parts with, "0 7 . 1", by the letter
/// the import reads them as: "(a)" for the first. (The question's number has
/// two digits in them: "1.1 million people" is an amount.)
pub(crate) fn printed_labels(pages: &[LayoutPage], q: &LayoutQuestion) -> Vec<(char, String)> {
    static LABEL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d) ?(\d) ?\. ?(\d{1,2})(?:\s|$)").unwrap());
    let mut out: Vec<(char, String)> = Vec::new();
    for &(p, l) in &q.lines {
        let t = plain_line(&pages[p].lines[l].text);
        let Some(c) = LABEL_RE.captures(t.trim()) else { continue };
        let number = [&c[1], &c[2]].concat();
        let Some(part) = c[3].parse::<u8>().ok().filter(|k| (1..=26).contains(k)) else { continue };
        let letter = (b'a' + part - 1) as char;
        if number.parse() == Ok(q.number) && out.last().map_or(part == 1, |o| (o.0 as u8) < letter as u8) {
            out.push((letter, format!("{number}.{part}")));
        }
    }
    out
}

/// The card's text with those labels at the head of its parts.
fn label_parts(content: &str, labels: &[(char, String)]) -> String {
    let (mut from, mut code) = (0, false);
    let lines = content.split('\n').map(|line| {
        code ^= line.trim_start().starts_with("```");
        let bare = line.trim_start_matches('*');
        let at = labels[from..].iter().position(|(letter, _)| !code && bare.starts_with(&format!("({letter})")));
        let Some(at) = at else { return line.to_string() };
        from += at + 1;
        let (label, rest) = (&labels[from - 1].1, &bare[3..]);
        // ("**(a)** Name it", or a whole line in bold.)
        let stars = &line[..line.len() - line.trim_start_matches('*').len()];
        let rest = if rest.starts_with(stars) { rest[stars.len()..].trim_start().to_string() } else { format!("{stars}{}", rest.trim_start()) };
        format!("**{label}** {rest}").trim_end().to_string()
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The parts a card names by letter, where its text sends the reader to one by
/// the number the paper prints: AQA's "Use your answer from Question 07.4" is
/// about the part the card calls (d).
fn name_parts(content: &str, number: u32) -> String {
    static QUESTION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bquestions?(?:\s+parts?)?").unwrap());
    static PART_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^((?:[\s*,–-]|and\b|or\b|to\b|both\b)*)0?(\d{1,3})\s?\.\s?(\d{1,2})(?:\D|$)").unwrap());
    let mut out = String::with_capacity(content.len());
    let mut from = 0;
    for named in QUESTION_RE.find_iter(content) {
        out.push_str(&content[from..named.end()]);
        from = named.end();
        while let Some(c) = PART_RE.captures(&content[from..]).filter(|c| c[2].parse() == Ok(number)) {
            let letter = c[3].parse::<u8>().ok().filter(|k| (1..=26).contains(k)).map(|k| (b'a' + k - 1) as char);
            let Some(letter) = letter.filter(|l| content.lines().any(|t| t.trim_start_matches(['\\', '*', ' ']).starts_with(&format!("({l})")))) else { break };
            out.push_str(&format!("{}{number}({letter})", &c[1]));
            from += c.get(3).map_or(0, |m| m.end());
        }
    }
    out.push_str(&content[from..]);
    out
}

/// The word "a" between two amounts, read as one of the signs of a formula:
/// "At 50 °C a 25 cm³ sample", "an eyepiece of a ×10 lens".
fn words_in_formulas(content: &str) -> String {
    static IN_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\text\{([^{}$]*)\} ?\\mathrm\{([aI])\} ?\\text\{([^{}$]*)\}").unwrap());
    static AMOUNT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"( ?)(\$?)\\mathrm\{a\} (\d|\\times *\d)").unwrap());
    static BRACKET_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" ?\(\\mathrm\{a\}\$ (\p{Ll}{2,})").unwrap());
    if !content.contains(r"\mathrm{a}") && !content.contains(r"\mathrm{I}") {
        return content.to_string();
    }
    // (Twice: "so shall I go and get a needle".)
    let content = IN_TEXT_RE.replace_all(content, r"\text{$1$2$3}").into_owned();
    let content = IN_TEXT_RE.replace_all(&content, r"\text{$1$2$3}").into_owned();
    // (Inside a group of the formula, "\underline{…}", it cannot end there.)
    let grouped = |at: usize| {
        let open = content[..at].rfind('$').map_or(0, |k| k + 1);
        content[open..at].matches('{').count() > content[open..at].matches('}').count()
    };
    let content = AMOUNT_RE.replace_all(&content, |c: &regex::Captures| match c[2].is_empty() {
        true if grouped(c.get(0).map_or(0, |m| m.start())) => c[0].to_string(),
        true => format!("$ a ${}", &c[3]),
        false => format!("{}a ${}", &c[1], &c[3]),
    });
    BRACKET_RE.replace_all(&content, "$$ (a $1").into_owned()
}

/// An allocation of a question that the paper prints a star after: how many
/// marks, and which of the question's allocations of as many it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StarredMarks {
    marks: u32,
    turn: usize,
}

/// The allocations of a question that the paper prints a star after ("[40]*",
/// OCR English Literature), for the quality of its writing: the checks read
/// them without it.
pub(crate) fn starred_marks(pages: &[LayoutPage], q: &LayoutQuestion) -> Vec<StarredMarks> {
    starred(q.lines.iter().map(|&(p, l)| plain_line(&pages[p].lines[l].text)))
}

fn starred(lines: impl Iterator<Item = String>) -> Vec<StarredMarks> {
    static ALLOCATION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d{1,2})\]\s*(\*?)$").unwrap());
    let mut seen: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    for line in lines {
        let Some(c) = ALLOCATION_RE.captures(line.trim_end()) else { continue };
        let Ok(marks) = c[1].parse() else { continue };
        if !c[2].is_empty() {
            out.push(StarredMarks { marks, turn: seen.iter().filter(|m| **m == marks).count() });
        }
        seen.push(marks);
    }
    out
}

/// Room as the paper leaves it: the numbers of a row stand evenly apart
/// ("17  21  24"), the steps of a method level with each other ("Step 9  If",
/// "Step 10  Output", Edexcel D1 Jun 2022 Q6), and an allocation after the sum
/// its part gives to complete (Eduqas Maths Jun 2023 C1F Q1).
fn even_rows(content: &str) -> String {
    const WIDE: &str = "\u{2003}\u{2003}";
    static ROW_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-?\d+(?:\.\d+)?(?:[ \u{2003}]+-?\d+(?:\.\d+)?){4,}$").unwrap());
    static STEP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\p{Lu}\p{Ll}+) (\d{1,2})([ \u{2003}]+)(\S)").unwrap());
    // (One number with the space of its thousands, "12 500", or millions.)
    static THOUSANDS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-?\d{1,3}(?: \d{3}){1,2}(?:\.\d+)?$").unwrap());
    let thousands = |row: &str| row.split('\u{2003}').any(|n| THOUSANDS_RE.is_match(n.trim()));
    static COMPLETE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\W*(?:\([a-z]+\)|\d+\.\d+)\**\s*)*Complete (?:this|the)\b[^|]*[.:]$").unwrap());
    static GAP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\.{4,}|…|_{4,}|\\square).*=|=.*(?:\.{4,}|…|_{4,}|\\square)").unwrap());
    let mut lines: Vec<String> = content.split('\n').map(str::to_string).collect();
    let mut code = false;
    for i in 0..lines.len() {
        code ^= lines[i].trim_start().starts_with("```");
        if code {
            continue;
        }
        if lines[i].contains(WIDE) && ROW_RE.is_match(&lines[i]) && !thousands(&lines[i]) {
            lines[i] = lines[i].split([' ', '\u{2003}']).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(WIDE);
        }
        let step = |t: &str| STEP_RE.captures(t).map(|c| (c[1].to_string(), c[2].parse::<u32>().unwrap_or(0), c[3].contains(WIDE), c.get(3).map_or(0..0, |m| m.range())));
        if let (Some(above), Some(own)) = (i.checked_sub(1).and_then(|k| step(&lines[k])), step(&lines[i])) {
            if above.0 == own.0 && own.1 == above.1 + 1 && above.2 && !own.2 {
                lines[i].replace_range(own.3, WIDE);
            }
        }
        if COMPLETE_RE.is_match(&lines[i]) {
            let printed: Vec<usize> = (i + 1..lines.len()).filter(|&k| !lines[k].trim().is_empty()).take(3).collect();
            let &[tag, sum, ..] = printed.as_slice() else { continue };
            let ends = printed.get(2).is_none_or(|&k| lines[k].starts_with('(') || lines[k].starts_with("**"));
            if ends && TAGGED_RE.is_match(&lines[tag]) && lines[tag].starts_with("**[") && GAP_RE.is_match(&lines[sum]) && !lines[sum].contains("mark") {
                lines.swap(tag, sum);
            }
        }
    }
    lines.join("\n")
}

/// The card's text with a blank line after each allocation, before what
/// follows it, its stars as printed, and its parts by the names they have.
pub fn finish(content: &str, number: u32, stars: &[StarredMarks], labels: &[(char, String)]) -> String {
    // (The star of the question's own number, "3 *", goes with the number.)
    static OWN_STAR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\\?\* +(\p{Lu})").unwrap());
    let content = OWN_STAR_RE.replace(content, "$1");
    let content = AND_RE.replace(content.trim_start(), |c: &regex::Captures| format!("{}{}", if c[2].is_empty() && !c[1].is_empty() { &c[1] } else { &c[3] }, &c[4]));
    let content = CHOICE_RE.replace(&content, |c: &regex::Captures| if c[0].to_lowercase().contains("section") { format!("{}{}", &c[1], &c[2]) } else { c[0].to_string() });
    let content = label_parts(&content, labels);
    let content = even_rows(&words_in_formulas(&name_parts(&content, number)));
    let lines: Vec<&str> = content.split('\n').collect();
    let mut out = String::with_capacity(content.len() + 16);
    let mut code = false;
    let mut turns = vec![0; stars.len()];
    for (i, line) in lines.iter().enumerate() {
        code ^= line.trim_start().starts_with("```");
        // ("*(a)* State" is a label in italics.)
        let italic = |c: &regex::Captures| c.get(2).is_some() && !line.starts_with('\\') && line[c[0].len()..].starts_with('*');
        match STAR_RE.captures(line).filter(|c| !code && !italic(c)) {
            Some(c) => {
                out.push_str(&c.get(2).map_or(r"\* ".to_string(), |part| format!(r"\*({}", part.as_str())));
                out.push_str(&line[c[0].len()..]);
            }
            // (Twice: a cell ends where the next begins.)
            None if !code && line.starts_with('|') => out.push_str(&BELOW_RE.replace_all(&BELOW_RE.replace_all(line, "| $$-$1$$ $2"), "| $$-$1$$ $2")),
            None => out.push_str(line),
        }
        let mut star = false;
        for (turn, s) in turns.iter_mut().zip(stars) {
            if !code && line.ends_with(&format!("**[{} marks]**", s.marks)) {
                star |= *turn == s.turn;
                *turn += 1;
            }
        }
        if star {
            out.push_str(r"\*");
        }
        let Some(next) = lines.get(i + 1) else { break };
        out.push('\n');
        let words = |l: &str| l.split_whitespace().filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2).count();
        let apart = TAGGED_RE.is_match(line) && !WITH_TAG_RE.is_match(next) || CAPTION_RE.is_match(line) && words(next) >= 5 && !next.starts_with(['|', '!']) || SOURCE_RE.is_match(next) && !line.trim().is_empty() && !SOURCE_RE.is_match(line);
        if !code && apart {
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    fn finish(content: &str) -> String {
        super::finish(content, 7, &[], &[])
    }

    #[test]
    fn a_part_has_the_label_the_paper_prints() {
        let labels = [('a', "07.1".to_string()), ('b', "07.2".to_string())];
        assert_eq!(super::finish("Figure 1 shows a cell.\n(a) One.\n**(b)** Use Question **07.1**.\n(c) Three.", 7, &[], &labels), "Figure 1 shows a cell.\n**07.1** One.\n**07.2** Use Question **07.1**.\n(c) Three.");
        assert_eq!(super::finish("```\n(a) x\n```\n(a)\nOne", 7, &[], &labels), "```\n(a) x\n```\n**07.1**\nOne");
    }

    #[test]
    fn a_part_is_named_as_the_card_names_it() {
        assert_eq!(finish("(a) One.\n(b) Two.\n(c) Use Question **07.1** and **07.2**."), "(a) One.\n(b) Two.\n(c) Use Question **7(a)** and **7(b)**.");
        assert_eq!(finish("Answer **either** Question 7.1 **or** Question 7.2.\n(a) Eins\n(b) Zwei"), "Answer **either** Question 7(a) **or** Question 7(b).\n(a) Eins\n(b) Zwei");
        // A figure's number, another question's part, a part the card has not.
        for same in ["(a) See Fig. 7.1 for the question", "(a) Your answer to Question 06.2", "(a) Only.\nQuestion 07.4 follows"] {
            assert_eq!(finish(same), same);
        }
    }

    #[test]
    fn a_row_and_a_list_of_steps_stand_evenly() {
        assert_eq!(finish("are\n17 21 24 14 23\u{2003}\u{2003}13\u{2003}\u{2003}15"), "are\n17\u{2003}\u{2003}21\u{2003}\u{2003}24\u{2003}\u{2003}14\u{2003}\u{2003}23\u{2003}\u{2003}13\u{2003}\u{2003}15");
        assert_eq!(finish("Step 9\u{2003}\u{2003}If $b > 0$\nStep 10 Output $c$\nStep 11 Stop"), "Step 9\u{2003}\u{2003}If $b > 0$\nStep 10\u{2003}\u{2003}Output $c$\nStep 11\u{2003}\u{2003}Stop");
        assert_eq!(finish("177 175 173 171\u{2003}\u{2003}169"), ["177", "175", "173", "171", "169"].join("\u{2003}\u{2003}"));
        for same in ["17 21 24 14 23", "12 500\u{2003}\u{2003}800\u{2003}\u{2003}900\u{2003}\u{2003}950\u{2003}\u{2003}975", "12 500\u{2003}\u{2003}13 200\u{2003}\u{2003}9 800", "Figure 1 shows it\nFigure 2 does not"] {
            assert_eq!(finish(same), same);
        }
    }

    #[test]
    fn an_allocation_follows_the_sum_to_complete() {
        assert_eq!(finish("(b) Complete this sum.\n**[1 mark]**\n\n$......+ 121 = 200$\n\n(c) Name it."), "(b) Complete this sum.\n$......+ 121 = 200$\n\n**[1 mark]**\n\n(c) Name it.");
        assert_eq!(super::finish("(a) Complete the equation.\n**[1 mark]**\n\n$......+ 121 = 200$", 7, &[], &[('a', "07.1".into())]), "**07.1** Complete the equation.\n$......+ 121 = 200$\n\n**[1 mark]**");
        let same = "(b) Complete the sentence.\n**[1 mark]**\n\nThe gas is ......\n(c) Name it.";
        assert_eq!(finish(same), same);
    }

    #[test]
    fn the_choice_of_a_section_is_no_part_of_its_question() {
        assert_eq!(finish("**Respond to TWO questions. Choose two questions from section B OR one question from section C. Write 300 words in German**.\n***Andorra***"), "**Write 300 words in German**.\n***Andorra***");
        for same in ["Answer TWO questions from Question 3(a) OR Question 3(b). In your answer you should make connections.", "Choose one question from section B.", "Answer ONE question from this section, using TWO of the texts you have studied. You must write about both."] {
            assert_eq!(finish(same), same);
        }
    }

    #[test]
    fn a_caption_and_the_name_of_a_source_stand_apart() {
        assert_eq!(finish("![Diagram](a.png)\n**Fig. 4.2**\nThe LED flashes when a button is pressed."), "![Diagram](a.png)\n**Fig. 4.2**\n\nThe LED flashes when a button is pressed.");
        assert_eq!(finish("(Source: www.example.org)\n**Extract C** Income tax"), "(Source: www.example.org)\n\n**Extract C** Income tax");
        for same in ["Fig. 1\n![Diagram](a.png)", "**Figure 2**\nA map", "Read **Extract C**\nthen answer", "Look at\nFigure 3 and say why it is so."] {
            assert_eq!(finish(same), same);
        }
    }

    #[test]
    fn what_follows_an_allocation_stands_apart_from_it() {
        assert_eq!(finish("(a) Name it.\n**[1 mark]**\nFigure 9 shows cities.\n(b) Why?\n**[4 marks]**"), "(a) Name it.\n**[1 mark]**\n\nFigure 9 shows cities.\n(b) Why?\n**[4 marks]**");
        for same in ["Which?\n**[1 mark]**\n- [MCQ:A] one", "Why?\n**[9 marks]**\n[+**3 SPaG marks**]", "Why?\n**[2 marks]**\n\nThen", "```\n**[2 marks]**\nx\n```"] {
            assert_eq!(finish(same), same);
        }
    }

    #[test]
    fn the_second_choice_of_a_paper_opens_its_card() {
        assert_eq!(finish("AND EITHER\n(a) One.\nOR\n(b) Two."), "EITHER\n(a) One.\nOR\n(b) Two.");
        for (printed, shown) in [("**AND EITHER**", "**EITHER**"), ("AND **EITHER**", "**EITHER**"), ("**AND** **EITHER**", "**EITHER**"), ("**And** either", "**And** either")] {
            assert_eq!(finish(&format!("{printed}\n(a) One.")), format!("{shown}\n(a) One."));
        }
        assert_eq!(finish("And so it was."), "And so it was.");
    }

    #[test]
    fn the_word_a_is_no_sign_of_a_formula() {
        assert_eq!(finish(r"At $50 ^{\circ}\mathrm{C} \mathrm{a} 25 \text{cm}^{3}$ sample"), r"At $50 ^{\circ}\mathrm{C}$ a $25 \text{cm}^{3}$ sample");
        assert_eq!(finish(r"has $\mathrm{a} \times10$ lens"), r"has a $\times10$ lens");
        assert_eq!(finish(r"$\underline{\text{use } \mathrm{a} \text{ lot}}$"), r"$\underline{\text{use a lot}}$");
        assert_eq!(finish(r"distance $r (\mathrm{a}$ law of the form"), r"distance $r$ (a law of the form");
        for same in [r"$\underline{\text{in } \mathrm{a} 25 \text{cm}^{3}}$ flask", r"$\mathrm{A} = (\sqrt{3}/4)\mathrm{a}^{2}$ where $\mathrm{a} =$ length", r"Task $1: \mathrm{a} =$ bx"] {
            assert_eq!(finish(same), same);
        }
    }

    #[test]
    fn a_star_printed_after_the_marks_stays() {
        let of = |lines: &[&str]| super::starred(lines.iter().map(|l| l.to_string()));
        assert_eq!(super::finish("Explore it.\n**[40 marks]**\nIn this extract", 1, &of(&["Explore it. [40]*"]), &[]), "Explore it.\n**[40 marks]**\\*\n\nIn this extract");
        assert_eq!(super::finish("Name it.\n**[4 marks]**", 1, &of(&["[40] *"]), &[]), "Name it.\n**[4 marks]**");
        // (Only the one that has it, of two that carry as many.)
        let stars = of(&["(a) One.", "[20]", "(b) Two.", "[20]*", "(c) Three.", "[5]"]);
        assert_eq!(super::finish("(a) One.\n**[20 marks]**\n(b) Two.\n**[20 marks]**\n(c) Three.\n**[5 marks]**", 1, &stars, &[]), "(a) One.\n**[20 marks]**\n\n(b) Two.\n**[20 marks]**\\*\n\n(c) Three.\n**[5 marks]**");
    }

    #[test]
    fn a_sign_stands_with_its_number_in_a_cell() {
        assert_eq!(finish("| A | - 1.0 | - 0.5 |\n| B | - | 2 - 1 |"), "| A | $-1.0$ | $-0.5$ |\n| B | - | 2 - 1 |");
    }

    #[test]
    fn a_star_at_the_head_of_a_line_is_no_bullet() {
        assert_eq!(finish("* (b) Interactions make the beam visible."), "\\*(b) Interactions make the beam visible.");
        assert_eq!(finish("\\*( d) Figure 12 shows two defects."), "\\*(d) Figure 12 shows two defects.");
        assert_eq!(finish("Lisez.\n* la pression = pressure"), "Lisez.\n\\* la pression = pressure");
        // (Of the number of the question: OCR Media Studies Jun 2023 Q3.)
        assert_eq!(finish("\\* How far does it challenge the stereotypes?"), "How far does it challenge the stereotypes?");
        assert_eq!(finish("*Othello* is a play"), "*Othello* is a play");
        assert_eq!(finish("*(a)* State one."), "*(a)* State one.");
    }
}
