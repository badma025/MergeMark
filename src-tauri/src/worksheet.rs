//! The question paper a worksheet compiles to: LaTeX laid out as the exam
//! boards lay out theirs. A cover (or a short heading), the questions
//! numbered in order with each part's marks in brackets at the right, and
//! answer space sized to the marks in one of three styles:
//!
//! - GCSE: space after each part. A maths question gets working space and a
//!   dotted answer line; any other gets dotted writing lines. Questions follow
//!   one another down the page.
//! - A level: each question starts a page, its parts' marks beside them,
//!   with ruled lines after it: at least three a mark, then to the foot of
//!   the page. A page it runs on to is headed "Question N continued".
//! - Question sheet: the questions and their marks, no answer space.
//!
//! No answer booklet is made: MergeMark 1.0 imports no mark schemes.

use regex::Regex;
use std::sync::LazyLock;

/// How the paper gives room for answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Gcse,
    ALevel,
    QuestionSheet,
}

impl Layout {
    /// The worksheet screen's name for a layout; the names of earlier
    /// versions ("lined", "compact") still work.
    pub fn from_name(name: Option<&str>) -> Self {
        match name.map(str::trim) {
            Some("gcse") => Layout::Gcse,
            Some("questionSheet") | Some("compact") => Layout::QuestionSheet,
            _ => Layout::ALevel,
        }
    }
}

/// What the paper says about calculators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Calculator {
    Allowed,
    NotAllowed,
    Unstated,
}

impl Calculator {
    pub fn from_name(name: Option<&str>) -> Self {
        match name.map(str::trim) {
            Some("notAllowed") => Calculator::NotAllowed,
            Some("unstated") => Calculator::Unstated,
            _ => Calculator::Allowed,
        }
    }
}

/// How the paper is set out, as the worksheet screen chose.
#[derive(Debug, Clone)]
pub struct PaperOptions {
    pub title: String,
    pub subject: String,
    pub school: String,
    /// Minutes allowed; `None`: from the marks ([`default_minutes`]).
    pub minutes: Option<u32>,
    /// The instructions to candidates, a line each.
    pub instructions: Vec<String>,
    pub cover: bool,
    pub layout: Layout,
    pub calculator: Calculator,
    /// "You must have:", the equipment line of a cover; empty: none.
    pub you_must_have: String,
    /// MergeMark's name in the footer and its logo on the cover.
    pub branding: bool,
    /// A reference printed in the cover's dark box ("9FM0/01"); empty: no box.
    pub paper_reference: String,
}

/// A question as the paper prints it.
#[derive(Debug, Clone)]
pub struct PaperQuestion {
    pub content: String,
    pub marks: i32,
    pub subject: String,
    pub math_snippet: String,
    pub is_code: bool,
}

/// What a worksheet with no questions answers, rather than a paper of none.
pub const NO_QUESTIONS: &str = "Add at least one question to the worksheet before compiling it.";

/// The time a paper of `marks` allows when none is given: 1.2 minutes a
/// mark, to the nearest 5 minutes, and at least 5.
pub fn default_minutes(marks: i32) -> u32 {
    let raw = (marks.max(0) as f64 * 1.2) / 5.0;
    ((raw.round() as u32) * 5).max(5)
}

/// "1 hour 30 minutes", as a paper prints its time.
pub fn time_in_words(minutes: u32) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    let unit = |n: u32, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    match (h, m) {
        (0, m) => unit(m, "minute", "minutes"),
        (h, 0) => unit(h, "hour", "hours"),
        (h, m) => format!("{} {}", unit(h, "hour", "hours"), unit(m, "minute", "minutes")),
    }
}

static FIGURE_REF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(fig(?:ure)?\.?)(\s*)(\d+)\b").unwrap());

/// A question's figures numbered in the paper's order: "Figure 3" in a
/// question taken from another paper becomes the paper's next figure
/// number, the same number wherever the question names it.
pub fn renumber_figures(content: &str, next: &mut u32) -> String {
    let mut map: Vec<(String, u32)> = Vec::new();
    FIGURE_REF
        .replace_all(content, |c: &regex::Captures| {
            let old = c[3].to_string();
            let new = match map.iter().find(|(o, _)| *o == old) {
                Some((_, n)) => *n,
                None => {
                    *next += 1;
                    map.push((old, *next));
                    *next
                }
            };
            format!("{}{}{}", &c[1], &c[2], new)
        })
        .into_owned()
}

/// The file a paper is saved as: its subject and title, then "Question
/// paper" (or the name given), without the characters a file name cannot
/// hold.
pub fn paper_file_stem(given: &str, subject: &str, title: &str) -> String {
    let clean = |s: &str| -> String {
        let kept: String = s.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
        kept.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(['.', ' ']).to_string()
    };
    let given = clean(given);
    let stem = if !given.is_empty() {
        given
    } else {
        let mut parts: Vec<String> = [subject, title].iter().map(|s| clean(s)).filter(|s| !s.is_empty()).collect();
        parts.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        parts.push("Question paper".into());
        parts.join(" - ")
    };
    stem.chars().take(120).collect::<String>().trim_end_matches(['.', ' ']).to_string()
}

/// A path in `dir` for `stem`.pdf that names no file there yet: "stem (2).pdf"
/// and so on after the first.
pub fn unused_pdf_path(dir: &std::path::Path, stem: &str) -> std::path::PathBuf {
    let mut path = dir.join(format!("{stem}.pdf"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).pdf"));
        n += 1;
    }
    path
}

fn is_maths(subject: &str) -> bool {
    let s = subject.to_lowercase();
    s.contains("math") || s.contains("further pure") || s.contains("statistics") || s.contains("mechanics")
}

/// A figure the question opens with: set beside the question's number,
/// its top level with the number's line (LaTeX would hold the number back
/// to the first line of text, under the figure).
static FIGURE_FIRST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*\\nopagebreak\\begin\{center\}(\\includegraphics\[[^\]]*\]\{[^}]*\})\\end\{center\}").unwrap()
});

fn open_with_figure_beside_number(content: &str) -> String {
    FIGURE_FIRST
        .replace(content, "\\hfill\\raisebox{\\dimexpr-\\height+\\ht\\strutbox\\relax}{${1}}\\hfill\\null\\par")
        .into_owned()
}

/// A part answered by ticking a box has its marks but no writing space: a
/// part (the text since the last part's marks) that says "Tick".
fn tick_box_parts_mark_only(content: &str) -> String {
    static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\partmark(?:working)?\{").unwrap());
    static TICK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\btick\b").unwrap());
    let mut out = String::with_capacity(content.len());
    let mut last = 0;
    for m in MARK.find_iter(content) {
        let part = &content[last..m.start()];
        out.push_str(part);
        out.push_str(if TICK.is_match(part) { "\\markonly{" } else { m.as_str() });
        last = m.end();
    }
    out.push_str(&content[last..]);
    out
}

/// A part answered on blanks of its own ("Play-safe strategy for Xander
/// is ____") has them for its answer space: its mark prints after the
/// last of them, with no more lines. AQA prints a part's mark before its
/// blanks; a mark already after them stays where it is.
fn marks_after_blanks(content: &str) -> String {
    static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:partmark|partmarkworking|markonly)\{(\d+)\}").unwrap());
    const BLANK: &str = "\\answerfill";
    const NEXT_PART: &str = "\\par\\needspace";
    let marks: Vec<regex::Captures> = MARK.captures_iter(content).collect();
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0;
    for (k, caps) in marks.iter().enumerate() {
        let mark = caps.get(0).unwrap();
        let before = &content[cursor..mark.start()];
        out.push_str(before);
        if before.trim_end().ends_with(BLANK) {
            out.push_str(&format!("\\markonly{{{}}}", &caps[1]));
            cursor = mark.end();
            continue;
        }
        let next_mark = marks.get(k + 1).map_or(content.len(), |c| c.get(0).unwrap().start());
        let part_end = content[mark.end()..next_mark].find(NEXT_PART).map_or(next_mark, |i| mark.end() + i);
        match content[mark.end()..part_end].rfind(BLANK) {
            Some(i) => {
                let blanks_end = mark.end() + i + BLANK.len();
                out.push_str(&content[mark.end()..blanks_end]);
                out.push_str(&format!("\\markonly{{{}}}", &caps[1]));
                cursor = blanks_end;
            }
            None => {
                out.push_str(mark.as_str());
                cursor = mark.end();
            }
        }
    }
    out.push_str(&content[cursor..]);
    out
}

/// What the teacher typed, printed as typed: every character LaTeX
/// reserves escaped. Not the repairs made for imported text.
fn latex_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '^' => out.push_str("\\textasciicircum{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            '{' | '}' | '$' | '&' | '#' | '_' | '%' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// The paper's LaTeX, or why there is none.
pub fn question_paper_latex(questions: &[PaperQuestion], opts: &PaperOptions) -> Result<String, String> {
    if questions.is_empty() {
        return Err(NO_QUESTIONS.into());
    }
    let total: i32 = questions.iter().map(|q| q.marks.max(0)).sum();
    let minutes = opts.minutes.filter(|m| *m > 0).unwrap_or_else(|| default_minutes(total));
    let title = latex_text(if opts.title.trim().is_empty() { "Practice paper" } else { opts.title.trim() });
    let subject = latex_text(opts.subject.trim());
    let school = latex_text(opts.school.trim());
    let header_title = if school.is_empty() { title.clone() } else { format!("{school} -- {title}") };

    let mut t = String::new();
    t.push_str(PREAMBLE);
    for (code, latex) in MATH_SYMBOLS {
        t.push_str(&format!("\\DeclareUnicodeCharacter{{{code:04X}}}{{\\ensuremath{{{latex}}}}}\n"));
    }
    for (code, latex) in TEXT_SYMBOLS {
        t.push_str(&format!("\\DeclareUnicodeCharacter{{{code:04X}}}{{{latex}}}\n"));
    }
    t.push_str(match opts.layout {
        Layout::Gcse => GCSE_SPACE,
        Layout::ALevel => A_LEVEL_SPACE,
        Layout::QuestionSheet => SHEET_SPACE,
    });
    // The pages as Edexcel's: no running title; a page a question runs on to
    // is headed "Question N continued"; the page number and "Turn over" at the foot.
    let _ = header_title;
    t.push_str("\\pagestyle{fancy}\n\\fancyhf{}\n\\renewcommand{\\headrulewidth}{0pt}\n");
    if opts.layout == Layout::ALevel {
        t.push_str("\\lhead{\\ifnum\\value{page}>\\value{qstart}\\ifx\\currentq\\empty\\else\\textbf{Question \\currentq\\ continued}\\fi\\fi}\n");
    }
    t.push_str("\\lfoot{\\small\\thepage}\n");
    if opts.branding {
        t.push_str("\\cfoot{\\scriptsize\\textcolor{gray!60}{Made with MergeMark}}\n");
    }
    t.push_str("\\rfoot{\\small\\textbf{\\textit{Turn over}} $\\blacktriangleright$}\n");
    t.push_str("\\fancypagestyle{cover}{\\fancyhf{}\\renewcommand{\\headrulewidth}{0pt}}\n");
    t.push_str("\\begin{document}\n");

    let calculator_line = match opts.calculator {
        Calculator::Allowed => Some("Calculators may be used."),
        Calculator::NotAllowed => Some("Calculators must \\textbf{not} be used."),
        Calculator::Unstated => None,
    };
    if opts.cover {
        cover(&mut t, questions, opts, &title, &subject, &school, minutes, total, calculator_line);
    } else {
        heading(&mut t, opts, &title, &subject, &school, minutes, total, calculator_line);
    }

    t.push_str("\\begin{enumerate}\n");
    let mut figures = 0u32;
    for (i, q) in questions.iter().enumerate() {
        let n = i + 1;
        let renumbered = renumber_figures(&q.content, &mut figures);
        let mut content = crate::validate::format_markdown_for_latex(&renumbered);
        let snippet = q.math_snippet.trim();
        if !snippet.is_empty() {
            let trimmed = content.trim_end();
            if trimmed.ends_with(snippet) {
                content = trimmed[..trimmed.len() - snippet.len()].trim_end().to_string();
            }
        }
        content = open_with_figure_beside_number(&content);
        // Every question's marks reach the page: one with no mark printed
        // gets its total, at its end.
        if !content.contains("\\partmark{") && q.marks > 0 {
            content.push_str(&format!("\\partmark{{{}}}", q.marks));
        }
        // A multiple-choice question is answered on its options: its marks
        // take no space. A maths question gets working space.
        if q.content.contains("[MCQ:") {
            content = content.replace("\\partmark{", "\\markonly{");
        } else if is_maths(&q.subject) || is_maths(&opts.subject) {
            content = content.replace("\\partmark{", "\\partmarkworking{");
        }
        content = tick_box_parts_mark_only(&content);
        content = marks_after_blanks(&content);
        let word = if q.marks == 1 { "mark" } else { "marks" };
        match opts.layout {
            Layout::ALevel => {
                if i > 0 || opts.cover {
                    t.push_str("\\clearpage\n");
                }
                t.push_str(&format!("\\setcounter{{qstart}}{{\\value{{page}}}}\\gdef\\currentq{{{n}}}\n"));
            }
            Layout::Gcse | Layout::QuestionSheet => t.push_str("\\needspace{6\\baselineskip}\n"),
        }
        t.push_str(&format!("\\item\\relax {content}\n"));
        if !q.math_snippet.is_empty() {
            if q.is_code {
                t.push_str(&format!("\\begin{{verbatim}}\n{}\n\\end{{verbatim}}\n", q.math_snippet));
            } else {
                t.push_str(&format!("\\[ {} \\]\n", q.math_snippet));
            }
        }
        if opts.layout == Layout::ALevel {
            t.push_str(&format!("\\questionlines{{{}}}\n", q.marks.max(0)));
        }
        t.push_str(&format!("\\questiontotal{{{n}}}{{{}}}{{{word}}}\n\n", q.marks));
    }
    t.push_str("\\end{enumerate}\n");
    t.push_str("\\vspace{0.8cm}\n\\begin{center}\n");
    t.push_str(&format!("\\textbf{{\\large TOTAL FOR PAPER IS {total} MARKS}}\\\\[0.2cm]\n\\textbf{{\\small END OF QUESTIONS}}\n"));
    t.push_str("\\end{center}\n\\rfoot{}\n\\end{document}\n");
    Ok(t)
}

/// The cover, set out as Edexcel's: a frame holding the candidate's
/// details (names, centre and candidate numbers), the school, the title,
/// the time, the reference, the subject, the equipment and the box the total
/// is written in; below it the calculator rule, instructions, information
/// and advice.
#[allow(clippy::too_many_arguments)]
fn cover(t: &mut String, questions: &[PaperQuestion], opts: &PaperOptions, title: &str, subject: &str, school: &str, minutes: u32, total: i32, calculator_line: Option<&str>) {
    let school_node = if school.is_empty() { String::new() } else { format!("\\node[anchor=west] at (0.6,-4.05) {{\\LARGE\\bfseries {school}}};\n") };
    let reference = latex_text(opts.paper_reference.trim());
    let reference_box = if reference.is_empty() {
        String::new()
    } else {
        format!(
            "\\fill[black!70, rounded corners=4pt] (9.2,-5.82) rectangle (16.4,-6.95);\n\\fill[white] (9.32,-5.94) rectangle (11.5,-6.83);\n\\node[anchor=west, align=left] at (9.45,-6.38) {{\\small\\bfseries Paper\\\\[-1pt]reference}};\n\\node at (13.95,-6.38) {{\\color{{white}}\\fontsize{{24}}{{26}}\\selectfont\\bfseries {reference}}};\n"
        )
    };
    let subject_line = if subject.is_empty() { title } else { subject };
    let must_have = latex_text(opts.you_must_have.trim());
    let frame = COVER_FRAME
        .replace("@SCHOOL@", &school_node)
        .replace("@TITLE@", title)
        .replace("@TIME@", &time_in_words(minutes))
        .replace("@REFERENCE@", &reference_box)
        .replace("@SUBJECT@", subject_line)
        .replace("@MUSTHAVE@", &must_have);
    t.push_str("\\thispagestyle{cover}\n");
    t.push_str(&frame);
    t.push_str("\n\\vspace{0.3cm}\n");
    if let Some(line) = calculator_line {
        t.push_str(&format!("{{\\noindent\\hspace*{{0.9cm}}\\parbox{{15cm}}{{\\bfseries {line}}}\\par}}\n\\vspace{{0.2cm}}\n"));
    }
    t.push_str("{\\noindent\\Large\\bfseries Instructions}\\par\n\\begin{itemize}[label={\\raisebox{-0.12em}{\\Large\\textbullet}}, leftmargin=0.8cm, itemsep=0.05cm, topsep=0.1cm]\n");
    for line in &opts.instructions {
        if !line.trim().is_empty() {
            t.push_str(&format!("\\item\\relax {}\n", latex_text(line.trim())));
        }
    }
    t.push_str("\\end{itemize}\n{\\noindent\\Large\\bfseries Information}\\par\n\\begin{itemize}[label={\\raisebox{-0.12em}{\\Large\\textbullet}}, leftmargin=0.8cm, itemsep=0.05cm, topsep=0.1cm]\n");
    let count = questions.len();
    t.push_str(&format!(
        "\\item There {} {count} question{} in this question paper. The total mark for this paper is {total}.\n",
        if count == 1 { "is" } else { "are" },
        if count == 1 { "" } else { "s" }
    ));
    t.push_str("\\item The marks for \\textbf{each} question are shown in brackets\\\\ -- \\textit{use this as a guide as to how much time to spend on each question.}\n\\end{itemize}\n");
    t.push_str("{\\noindent\\Large\\bfseries Advice}\\par\n\\begin{itemize}[label={\\raisebox{-0.12em}{\\Large\\textbullet}}, leftmargin=0.8cm, itemsep=0.05cm, topsep=0.1cm]\n\\item Read each question carefully before you start to answer it.\n\\item Try to answer every question.\n\\item Check your answers if you have time at the end.\n\\end{itemize}\n\\vfill\n");
    t.push_str("\\noindent\\hfill{\\large\\textbf{\\textit{Turn over}}} $\\blacktriangleright$");
    if opts.branding {
        t.push_str("\\\\[0.3cm]\n\\noindent\\hfill\\includegraphics[height=1.1cm]{mergemark_logo.png}");
    }
    t.push_str("\n\\clearpage\n");
}

/// Edexcel's cover frame, drawn: @-names are filled in by `cover`.
const COVER_FRAME: &str = r"\noindent\begin{tikzpicture}[x=1cm, y=1cm, every node/.style={inner sep=0pt}]
\useasboundingbox (0,0.1) rectangle (17,-12.0);
\draw[rounded corners=7pt, line width=1.3pt, black!55] (0.2,0) rectangle (16.8,-11.85);
\node[anchor=north] at (8.5,-0.2) {\footnotesize\bfseries Please check the examination details below before entering your candidate information};
\draw[rounded corners=7pt, line width=1.1pt, black!55] (0.6,-0.6) rectangle (16.4,-1.75);
\draw[line width=1.1pt, black!55] (10.3,-0.6) -- (10.3,-1.75);
\node[anchor=north west] at (0.8,-0.72) {\footnotesize Candidate surname};
\node[anchor=north west] at (10.5,-0.72) {\footnotesize Other names};
\node[anchor=north west] at (0.6,-2.0) {\small Centre Number};
\node[anchor=north west] at (5.4,-2.0) {\small Candidate Number};
\foreach \i in {0,...,4} \draw[line width=1.1pt, black!55] (0.6+0.9*\i,-2.5) rectangle (1.5+0.9*\i,-3.45);
\foreach \i in {0,...,3} \draw[line width=1.1pt, black!55] (5.4+0.9*\i,-2.5) rectangle (6.3+0.9*\i,-3.45);
@SCHOOL@\draw[rounded corners=7pt, line width=1.1pt, black!55] (0.6,-4.55) rectangle (16.4,-5.6);
\node[anchor=west] at (0.8,-5.08) {\LARGE\bfseries @TITLE@};
\node[anchor=north west] at (0.6,-5.95) {\small (Time: @TIME@)};
@REFERENCE@\draw[rounded corners=7pt, line width=1.1pt, black!55] (0.6,-6.95) rectangle (16.4,-9.35);
\node[anchor=north west, text width=15.3cm, align=left] at (0.85,-7.25) {\huge\bfseries @SUBJECT@};
\draw[rounded corners=7pt, line width=1.1pt, black!55] (0.6,-9.65) rectangle (13.7,-11.45);
\node[anchor=north west, text width=12.7cm, align=left] at (0.8,-9.82) {\bfseries You must have:\\ \mdseries @MUSTHAVE@};
\draw[rounded corners=7pt, line width=1.1pt, black!55] (13.95,-9.65) rectangle (16.4,-11.45);
\node[anchor=north] at (15.175,-9.82) {\footnotesize Total Marks};
\end{tikzpicture}
";

#[allow(clippy::too_many_arguments)]
fn heading(t: &mut String, opts: &PaperOptions, title: &str, subject: &str, school: &str, minutes: u32, total: i32, calculator_line: Option<&str>) {
    t.push_str("\\noindent\n");
    if !school.is_empty() {
        t.push_str(&format!("{{\\small\\textbf{{\\textcolor{{brandgray}}{{{school}}}}}}}\\\\[0.1cm]\n"));
    }
    if !subject.is_empty() {
        t.push_str(&format!("{{\\Large\\textbf{{{subject}}}}}\\\\[0.05cm]\n"));
    }
    t.push_str(&format!("{{\\large {title}}}\n\n\\vspace{{0.3cm}}\n"));
    t.push_str("\\noindent\\textbf{Name} \\makebox[7cm]{\\hrulefill}\n\n\\vspace{0.25cm}\n");
    t.push_str(&format!("\\noindent\\textbf{{Time}} {} \\hfill \\textbf{{Total marks}} {total}", time_in_words(minutes)));
    if let Some(line) = calculator_line {
        t.push_str(&format!(" \\hfill {line}"));
    }
    if !opts.you_must_have.trim().is_empty() {
        t.push_str(&format!("\\\\[0.15cm]\n\\textbf{{You must have:}} {}", latex_text(opts.you_must_have.trim())));
    }
    t.push_str("\n\n\\vspace{0.2cm}\n\\noindent{\\color{lightborder}\\rule{\\linewidth}{0.6pt}}\n\\vspace{0.3cm}\n\n");
}

/// The characters imported papers hold (and teachers type) that pdflatex
/// has no glyph for, as the maths that prints them, in text or maths. Each
/// was an error that dropped it from the paper: the ∆ of ∆H, ⇌, ⟶, the
/// dots ● of a matching question, a minus sign −.
const MATH_SYMBOLS: &[(u32, &str)] = &[
    (0x0391, "\\mathrm{A}"), (0x0392, "\\mathrm{B}"), (0x0393, "\\Gamma"), (0x0394, "\\Delta"), (0x0395, "\\mathrm{E}"),
    (0x0396, "\\mathrm{Z}"), (0x0397, "\\mathrm{H}"), (0x0398, "\\Theta"), (0x0399, "\\mathrm{I}"), (0x039A, "\\mathrm{K}"),
    (0x039B, "\\Lambda"), (0x039C, "\\mathrm{M}"), (0x039D, "\\mathrm{N}"), (0x039E, "\\Xi"), (0x039F, "\\mathrm{O}"),
    (0x03A0, "\\Pi"), (0x03A1, "\\mathrm{P}"), (0x03A3, "\\Sigma"), (0x03A4, "\\mathrm{T}"), (0x03A5, "\\Upsilon"),
    (0x03A6, "\\Phi"), (0x03A7, "\\mathrm{X}"), (0x03A8, "\\Psi"), (0x03A9, "\\Omega"), (0x2126, "\\Omega"),
    (0x03B1, "\\alpha"), (0x03B2, "\\beta"), (0x03B3, "\\gamma"), (0x03B4, "\\delta"), (0x03B5, "\\varepsilon"),
    (0x03B6, "\\zeta"), (0x03B7, "\\eta"), (0x03B8, "\\theta"), (0x03B9, "\\iota"), (0x03BA, "\\kappa"),
    (0x03BB, "\\lambda"), (0x03BC, "\\mu"), (0x03BD, "\\nu"), (0x03BE, "\\xi"), (0x03BF, "o"),
    (0x03C0, "\\pi"), (0x03C1, "\\rho"), (0x03C2, "\\varsigma"), (0x03C3, "\\sigma"), (0x03C4, "\\tau"),
    (0x03C5, "\\upsilon"), (0x03C6, "\\varphi"), (0x03C7, "\\chi"), (0x03C8, "\\psi"), (0x03C9, "\\omega"),
    (0x03D1, "\\vartheta"), (0x03D5, "\\phi"), (0x03D6, "\\varpi"), (0x03F5, "\\epsilon"),
    // Primes, arrowheads read as signs, the standard-state symbol ө
    (0x02B9, "'"), (0x02CA, "'"), (0x2032, "'"), (0x2033, "''"), (0x02C2, "<"), (0x02C3, ">"), (0x04E9, "\\ominus"),
    (0x2070, "^{0}"), (0x2071, "^{i}"), (0x2074, "^{4}"), (0x2075, "^{5}"), (0x2076, "^{6}"), (0x2077, "^{7}"),
    (0x2078, "^{8}"), (0x2079, "^{9}"), (0x207A, "^{+}"), (0x207B, "^{-}"), (0x207F, "^{n}"),
    (0x2080, "_{0}"), (0x2081, "_{1}"), (0x2082, "_{2}"), (0x2083, "_{3}"), (0x2084, "_{4}"), (0x2085, "_{5}"),
    (0x2086, "_{6}"), (0x2087, "_{7}"), (0x2088, "_{8}"), (0x2089, "_{9}"), (0x208A, "_{+}"), (0x208B, "_{-}"),
    (0x2109, "^{\\circ}\\mathrm{F}"), (0x2113, "\\ell"), (0x2102, "\\mathbb{C}"), (0x2115, "\\mathbb{N}"),
    (0x211A, "\\mathbb{Q}"), (0x211D, "\\mathbb{R}"), (0x2124, "\\mathbb{Z}"), (0x2153, "\\tfrac{1}{3}"), (0x2154, "\\tfrac{2}{3}"),
    (0x2194, "\\leftrightarrow"), (0x21C4, "\\rightleftarrows"), (0x21CB, "\\leftrightharpoons"), (0x21CC, "\\rightleftharpoons"),
    (0x21D0, "\\Leftarrow"), (0x21D2, "\\Rightarrow"), (0x21D4, "\\Leftrightarrow"), (0x27F5, "\\longleftarrow"),
    (0x27F6, "\\longrightarrow"), (0x27F7, "\\longleftrightarrow"),
    (0x2200, "\\forall"), (0x2202, "\\partial"), (0x2203, "\\exists"), (0x2205, "\\emptyset"), (0x2206, "\\Delta"),
    (0x2207, "\\nabla"), (0x2208, "\\in"), (0x2209, "\\notin"), (0x220B, "\\ni"), (0x220F, "\\prod"), (0x2211, "\\sum"),
    (0x2212, "-"), (0x2213, "\\mp"), (0x2215, "/"), (0x2217, "\\ast"), (0x2218, "\\circ"), (0x2219, "\\cdot"),
    (0x221A, "\\surd"), (0x221D, "\\propto"), (0x221E, "\\infty"), (0x2220, "\\angle"), (0x2223, "\\mid"),
    (0x2225, "\\parallel"), (0x2227, "\\wedge"), (0x2228, "\\vee"), (0x2229, "\\cap"), (0x222A, "\\cup"), (0x222B, "\\int"),
    (0x2234, "\\therefore"), (0x2235, "\\because"), (0x223C, "\\sim"), (0x2245, "\\cong"), (0x2248, "\\approx"),
    (0x2260, "\\ne"), (0x2261, "\\equiv"), (0x2264, "\\le"), (0x2265, "\\ge"), (0x226A, "\\ll"), (0x226B, "\\gg"),
    (0x2282, "\\subset"), (0x2283, "\\supset"), (0x2286, "\\subseteq"), (0x2287, "\\supseteq"), (0x2295, "\\oplus"),
    (0x2297, "\\otimes"), (0x22A5, "\\perp"), (0x22C5, "\\cdot"),
    // A large bracket drawn in pieces prints once, at its top piece
    (0x239B, "("), (0x239E, ")"), (0x23A1, "["), (0x23A4, "]"), (0x23A7, "\\{"), (0x23AB, "\\}"), (0x23D0, "|"), (0x2502, "|"),
    (0x25A0, "\\blacksquare"), (0x25A2, "\\square"), (0x25AA, "\\blacksquare"), (0x25AB, "\\square"), (0x25B2, "\\blacktriangle"),
    (0x25B3, "\\triangle"), (0x25B6, "\\blacktriangleright"), (0x25BA, "\\blacktriangleright"), (0x25BC, "\\blacktriangledown"),
    (0x25BD, "\\triangledown"), (0x25C0, "\\blacktriangleleft"), (0x25C4, "\\blacktriangleleft"), (0x25C6, "\\blacklozenge"),
    (0x25C7, "\\lozenge"), (0x25CB, "\\bigcirc"), (0x25CF, "\\bullet"), (0x25EF, "\\bigcirc"), (0x2605, "\\bigstar"),
    (0x2606, "\\star"), (0x2666, "\\blacklozenge"),
];

/// The rest, as text: quotes, a large bracket's other pieces (nothing), and
/// what the import could not read (U+FFFD), a "?" where the paper had a symbol.
const TEXT_SYMBOLS: &[(u32, &str)] = &[
    (0x02BB, "\\textquoteleft{}"), (0x02BC, "\\textquoteright{}"),
    (0x239C, ""), (0x239D, ""), (0x239F, ""), (0x23A0, ""), (0x23A2, ""), (0x23A3, ""), (0x23A5, ""), (0x23A6, ""),
    (0x23A8, ""), (0x23A9, ""), (0x23AA, ""), (0x23AC, ""), (0x23AD, ""), (0x23AE, ""),
    (0x02F2, "\\textbf{?}"), (0xFFFD, "\\textbf{?}"),
];

const PREAMBLE: &str = r"\documentclass[11pt,a4paper]{article}
\usepackage[T1]{fontenc}
\usepackage[top=2.0cm, bottom=2.4cm, left=2.0cm, right=2.0cm, headheight=24pt, headsep=0.6cm, footskip=1.1cm]{geometry}
\usepackage{amsmath, amssymb, mathtools, bm, microtype, graphicx, xcolor, mdframed, parskip, enumitem, tabularx, lastpage, needspace, array}
\usepackage[scaled=0.92]{helvet}
\renewcommand{\familydefault}{\sfdefault}
\usepackage{fancyhdr}
\usepackage{tikz}
\definecolor{branddark}{HTML}{0F172A}
\definecolor{brandgray}{HTML}{475569}
\definecolor{lightborder}{HTML}{CBD5E1}
\definecolor{ruledline}{HTML}{A0A0A0}
% Ticks, crosses and boxes that questions print: Tick (✓) one box.
\DeclareUnicodeCharacter{2713}{\ensuremath{\checkmark}}
\DeclareUnicodeCharacter{2714}{\ensuremath{\checkmark}}
\DeclareUnicodeCharacter{2717}{\ensuremath{\times}}
\DeclareUnicodeCharacter{2610}{\ensuremath{\square}}
\DeclareUnicodeCharacter{2612}{\ensuremath{\boxtimes}}
\DeclareUnicodeCharacter{25A1}{\ensuremath{\square}}
% A blank a question prints to write on: \answerfill runs to the end of its
% line, with 7mm clear above it; \answerblank is short, in a sentence or a table.
\newcommand{\answerfill}{\leavevmode\rule{0pt}{7mm}\hrulefill\par}
\newcommand{\answerblank}{\rule[-0.4ex]{3cm}{0.4pt}}
% The number of a line a source counts, at the right as in its margin (on a line
% of its own when the words leave no room).
\newcommand{\linecount}[1]{\unskip\nobreak\hfill\penalty50\hskip1em\null\nobreak\hfill{\footnotesize #1}}
\newcommand{\digitbox}{\framebox(13,15){}}
\newcommand{\centreboxes}{\digitbox\digitbox\digitbox\digitbox\digitbox}
\newcommand{\candidateboxes}{\digitbox\digitbox\digitbox\digitbox}
\setlength{\parskip}{0pt}
\setlength{\parindent}{0pt}
\widowpenalty=10000
\clubpenalty=10000
\displaywidowpenalty=10000
\setlist{topsep=0.35cm, parsep=0.2cm, itemsep=0.5cm, leftmargin=0.8cm, labelsep=0.4cm}
\setlist[enumerate,1]{label=\textbf{\arabic*}, leftmargin=*}
\setlist[itemize]{label=\textbullet, leftmargin=1.4em, itemsep=0.2em, topsep=0.2em}
\newcounter{qstart}
\def\currentq{}
\newcount\linesleft
% n lines of answer space, each 8mm, breaking across pages as they need:
% #2 draws one line (a rule, dots, or nothing for working space).
\newcommand{\answerlines}[2]{\par\linesleft=#1\relax
  \loop\ifnum\linesleft>0 \noindent\vrule width 0pt height 8mm #2\par\advance\linesleft by -1 \repeat}
\newcommand{\ruledline}{{\color{ruledline}\leaders\hrule height 0.4pt\hfill}}
\newcommand{\dottedline}{{\color{gray}\dotfill}}
\newcommand{\blankline}{\hfill}
% A part's marks alone, at the right, as the boards print them.
\newcommand{\markonly}[1]{\par\nopagebreak\hfill\textbf{(#1)}\par}
% The question's total, closing it with a rule.
\newcommand{\questiontotal}[3]{\par\nopagebreak\vspace{0.25cm}\hfill\textbf{(Total for Question #1 is #2 #3)}\par\nopagebreak
  \vspace{0.1cm}\noindent{\color{lightborder}\rule{\linewidth}{0.6pt}}\par\vspace{0.4cm}}
";

/// GCSE: space after each part, sized by its marks.
const GCSE_SPACE: &str = r"% Writing lines: two a mark, from two to twenty-four.
\newcommand{\partmark}[1]{\par\nopagebreak\answerlines{\ifnum#1<1 2\else\ifnum#1>12 24\else\numexpr2*#1\relax\fi\fi}{\dottedline}\nopagebreak\hfill\textbf{(#1)}\par}
% Working space, three lines a mark, then the answer line.
\newcommand{\partmarkworking}[1]{\par\nopagebreak\answerlines{\ifnum#1<1 3\else\ifnum#1>10 30\else\numexpr3*#1\relax\fi\fi}{\blankline}\nopagebreak
  \hfill\makebox[5.5cm]{\dottedline}\par\nopagebreak\hfill\textbf{(#1)}\par}
\newcommand{\questionlines}[1]{}
";

/// A level: the parts' marks beside them; ruled lines after the question.
const A_LEVEL_SPACE: &str = r"\newcommand{\partmark}[1]{\markonly{#1}}
\newcommand{\partmarkworking}[1]{\markonly{#1}}
% Lines as Edexcel rules them: 7.05 mm apart, evenly to the foot of the
% page, from where the question's text starts. A question gets two lines a
% mark (at least eight): its page filled, and more pages while it needs
% them, with room kept for the total on the last.
\makeatletter
\newcommand{\fillline}{\hbox to\textwidth{\hskip\@totalleftmargin\hbox to\linewidth{\ruledline}\hss}}
\makeatother
\newdimen\linesneeded
\newdimen\linesroom
\newcommand{\filllines}{\par\hrule height 0pt\relax\xleaders\vbox to 7.05mm{\vfill\fillline}\vfill}
\newcommand{\questionlines}[1]{\par\linesneeded=\dimexpr7.05mm*\ifnum#1<4 8\else\numexpr2*#1\relax\fi\relax
  \loop\linesroom=\dimexpr\pagegoal-\pagetotal-2.4cm\relax
  \ifdim\linesneeded>\linesroom\advance\linesneeded by -\linesroom\filllines\newpage\repeat
  \filllines}
";

/// A question sheet: the marks, no space.
const SHEET_SPACE: &str = r"\newcommand{\partmark}[1]{\markonly{#1}}
\newcommand{\partmarkworking}[1]{\markonly{#1}}
\newcommand{\questionlines}[1]{}
";

#[cfg(test)]
mod tests {
    use super::*;

    fn options(layout: Layout) -> PaperOptions {
        PaperOptions {
            title: "Mock".into(),
            subject: "GCSE Physics".into(),
            school: String::new(),
            minutes: None,
            instructions: vec!["Use black ink or ball-point pen.".into()],
            cover: true,
            layout,
            calculator: Calculator::Allowed,
            you_must_have: String::new(),
            branding: false,
            paper_reference: String::new(),
        }
    }

    fn question(content: &str, marks: i32, subject: &str) -> PaperQuestion {
        PaperQuestion { content: content.into(), marks, subject: subject.into(), math_snippet: String::new(), is_code: false }
    }

    #[test]
    fn a_paper_of_no_questions_is_refused() {
        assert_eq!(question_paper_latex(&[], &options(Layout::Gcse)), Err(NO_QUESTIONS.to_string()));
    }

    #[test]
    fn the_time_is_rounded_and_printed_in_words() {
        assert_eq!(default_minutes(52), 60);
        assert_eq!(default_minutes(80), 95);
        assert_eq!(default_minutes(0), 5);
        assert_eq!(time_in_words(45), "45 minutes");
        assert_eq!(time_in_words(60), "1 hour");
        assert_eq!(time_in_words(65), "1 hour 5 minutes");
        assert_eq!(time_in_words(150), "2 hours 30 minutes");
        assert_eq!(time_in_words(1), "1 minute");
    }

    #[test]
    fn figures_are_numbered_in_the_papers_order() {
        let mut next = 0;
        let first = renumber_figures("Figure 3 shows a plank, as shown in Figure 3. Fig. 5 is a graph.", &mut next);
        assert_eq!(first, "Figure 1 shows a plank, as shown in Figure 1. Fig. 2 is a graph.");
        let second = renumber_figures("Figure 1 shows a circuit.", &mut next);
        assert_eq!(second, "Figure 3 shows a circuit.");
        assert_eq!(renumber_figures("No figures here, 3 metres.", &mut next), "No figures here, 3 metres.");
    }

    #[test]
    fn a_paper_is_named_for_its_subject_and_title() {
        assert_eq!(paper_file_stem("", "A Level Mathematics", "Mock 1"), "A Level Mathematics - Mock 1 - Question paper");
        assert_eq!(paper_file_stem("", "", "Practice paper"), "Practice paper - Question paper");
        assert_eq!(paper_file_stem("", "Physics", "physics"), "Physics - Question paper");
        assert_eq!(paper_file_stem("", "GCSE Maths: Paper 1/2", "Mock?"), "GCSE Maths Paper 1 2 - Mock - Question paper");
        assert_eq!(paper_file_stem("Year 11 test", "x", "y"), "Year 11 test");
        let dir = std::env::temp_dir().join(format!("mm_names_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unused_pdf_path(&dir, "Mock"), dir.join("Mock.pdf"));
        std::fs::write(dir.join("Mock.pdf"), b"").unwrap();
        assert_eq!(unused_pdf_path(&dir, "Mock"), dir.join("Mock (2).pdf"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each part's marks print as the boards print them, "(3)", and give
    /// the GCSE layout its answer space: working space and an answer line
    /// for maths, writing lines otherwise, none for multiple choice.
    #[test]
    fn marks_print_in_brackets_and_set_the_answer_space() {
        let qs = [
            question("(a) Explain why. **[2 marks]**\n\n(b) State one use. **[1 mark]**", 3, "GCSE Physics"),
            question("Work out 3 + 4. **[1 mark]**", 1, "GCSE Mathematics (Edexcel)"),
            question("Which is a vector?\n- [MCQ:A] mass\n- [MCQ:B] force", 1, "GCSE Physics"),
            question("Describe the method.", 6, "GCSE Physics"),
        ];
        let tex = question_paper_latex(&qs, &options(Layout::Gcse)).unwrap();
        assert!(!tex.contains("[2 marks]") && !tex.contains("[1 mark]"), "{tex}");
        assert!(tex.contains("Explain why. \\partmark{2}") || tex.contains("Explain why.\\partmark{2}") || tex.contains("\\partmark{2}"), "{tex}");
        assert!(tex.contains("\\partmarkworking{1}"), "maths gets working space: {tex}");
        assert!(tex.contains("\\markonly{1}"), "multiple choice gets none: {tex}");
        assert!(tex.contains("Describe the method.\\partmark{6}"), "a question with no printed mark gets its total: {tex}");
        assert!(tex.contains("\\questiontotal{4}{6}{marks}"), "{tex}");
        assert_eq!(tex.matches("\\clearpage").count(), 1, "GCSE questions follow one another, after the cover: {tex}");
    }

    /// The A level layout starts each question on a page, heads a page it
    /// runs on to "Question N continued", and sizes its lines to the marks.
    #[test]
    fn an_a_level_paper_gives_each_question_its_pages() {
        let qs = [question("Find $x$. **[3 marks]**", 3, "A Level Mathematics (Edexcel)"), question("Prove it. **[11 marks]**", 11, "A Level Mathematics (Edexcel)")];
        let tex = question_paper_latex(&qs, &options(Layout::ALevel)).unwrap();
        assert_eq!(tex.matches("\\clearpage").count(), 3, "the cover's, then each question's: {tex}");
        assert!(tex.contains("\\gdef\\currentq{2}") && tex.contains("Question \\currentq\\ continued"), "{tex}");
        assert!(tex.contains("\\questionlines{11}"), "{tex}");
        assert!(!tex.contains("Question 2 continued"), "no fixed blank continuation pages: {tex}");
    }

    /// The ticks and boxes questions print ("Tick (✓) one box") are
    /// characters pdflatex knows, not errors that drop them from the paper.
    #[test]
    fn ticks_and_boxes_are_typeset() {
        let tex = question_paper_latex(&[question("Tick (✓) one box. ☐ □ ✗ ✔ ☒ **[1 mark]**", 1, "Physics")], &options(Layout::Gcse)).unwrap();
        for code in ["2713", "2714", "2717", "2610", "2612", "25A1"] {
            assert!(tex.contains(&format!("\\DeclareUnicodeCharacter{{{code}}}")), "{code}");
        }
    }

    /// The symbols imported papers hold that pdflatex has no glyph for
    /// print: each was an error that dropped it (the ∆ of ∆H in 6
    /// Chemistry papers, the ● of Edexcel Biology's matching questions).
    #[test]
    fn symbols_pdflatex_has_no_glyph_for_are_declared() {
        let tex = question_paper_latex(&[question("$\\text{∆}H = −789$ kJ, A ⇌ B ⟶ C. ● fatty acids, f′(x), x�", 1, "Chemistry")], &options(Layout::Gcse)).unwrap();
        for declared in ["{2206}{\\ensuremath{\\Delta}}", "{2212}{\\ensuremath{-}}", "{21CC}{\\ensuremath{\\rightleftharpoons}}", "{27F6}{\\ensuremath{\\longrightarrow}}", "{25CF}{\\ensuremath{\\bullet}}", "{2032}{\\ensuremath{'}}", "{0394}{\\ensuremath{\\Delta}}", "{FFFD}{\\textbf{?}}"] {
            assert!(tex.contains(&format!("\\DeclareUnicodeCharacter{declared}")), "{declared}");
        }
        let codes: Vec<u32> = MATH_SYMBOLS.iter().chain(TEXT_SYMBOLS).map(|(c, _)| *c).collect();
        let mut unique = codes.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), codes.len(), "each character is declared once");
    }

    /// A part answered by ticking a box has its marks but no writing lines.
    #[test]
    fn a_tick_box_part_gets_no_writing_lines() {
        let qs = [question("(a) Which is a vector?\n\n**[1 mark]**\nTick (✓) one box.\nmass\nforce\n\n(b) Explain why.\n\n**[2 marks]**", 3, "GCSE Physics")];
        let tex = question_paper_latex(&qs, &options(Layout::Gcse)).unwrap();
        assert!(tex.contains("\\markonly{1}") && tex.contains("\\partmark{2}"), "{tex}");
    }

    /// A part answered on its own blanks ("Play-safe strategy for Xander is
    /// ____") gets no more lines, and its mark goes after them, as
    /// Edexcel prints a mark: at the end of the part's answer space.
    #[test]
    fn a_part_answered_on_its_blanks_has_its_mark_after_them() {
        let qs = [question("(b) State the play-safe strategy for each player.\n\n**[1 mark]**\nPlay-safe strategy for Xander is ________\nPlay-safe strategy for Yvonne is ________\n\n(c) Explain why. **[2 marks]**", 3, "A Level Mathematics")];
        let tex = question_paper_latex(&qs, &options(Layout::Gcse)).unwrap();
        assert!(tex.contains("Yvonne is \\answerfill\\markonly{1}"), "{tex}");
        assert!(!tex.contains("player. \\partmark") && !tex.contains("player.\\partmark"), "{tex}");
        assert!(tex.contains("Explain why. \\partmarkworking{2}"), "the next part keeps its own: {tex}");
        assert!(tex.contains("\\newcommand{\\answerfill}") && tex.contains("\\newcommand{\\answerblank}"), "{tex}");
    }

    /// What the teacher types for the cover prints as typed: an `&`, `#`,
    /// `_`, `%` or `$` in a title was a LaTeX error, and the repairs made
    /// for imported text ("B2" to "B^2") are not for it.
    #[test]
    fn the_teachers_details_print_as_typed() {
        let mut opts = options(Layout::Gcse);
        opts.title = "Year 10 & 11 mock #2".into();
        opts.school = "St_Mary's".into();
        opts.subject = "Maths 100% (set B2)".into();
        opts.paper_reference = "{Q}~1".into();
        opts.you_must_have = "Ruler, \\ protractor".into();
        opts.instructions = vec!["Spend $5 of time^2 on each.".into()];
        let tex = question_paper_latex(&[question("Find $x$. **[3 marks]**", 3, "Maths")], &opts).unwrap();
        for typed in ["Year 10 \\& 11 mock \\#2", "St\\_Mary's", "Maths 100\\% (set B2)", "\\{Q\\}\\textasciitilde{}1", "Ruler, \\textbackslash{} protractor", "Spend \\$5 of time\\textasciicircum{}2 on each."] {
            assert!(tex.contains(typed), "{typed}: {tex}");
        }
    }

    #[test]
    fn a_question_sheet_has_no_answer_space() {
        let tex = question_paper_latex(&[question("Find $x$. **[3 marks]**", 3, "Maths")], &options(Layout::QuestionSheet)).unwrap();
        assert!(tex.contains("\\newcommand{\\questionlines}[1]{}") && tex.contains("\\newcommand{\\partmarkworking}[1]{\\markonly{#1}}"), "{tex}");
    }

    /// The cover claims nothing the paper is not, and says what the
    /// teacher chose about calculators and equipment.
    #[test]
    fn the_cover_says_what_was_chosen_and_nothing_more() {
        let qs = [question("Find $x$. **[3 marks]**", 3, "Maths")];
        let mut opts = options(Layout::Gcse);
        opts.calculator = Calculator::NotAllowed;
        opts.you_must_have = "Ruler, protractor".into();
        opts.minutes = Some(90);
        let tex = question_paper_latex(&qs, &opts).unwrap();
        assert!(!tex.to_lowercase().contains("official"), "{tex}");
        assert!(tex.contains("Calculators must \\textbf{not} be used.") && !tex.contains("Permitted"), "{tex}");
        assert!(tex.contains("You must have:\\\\ \\mdseries Ruler, protractor"), "{tex}");
        assert!(tex.contains("1 hour 30 minutes") && tex.contains("Advice") && tex.contains("Total Marks"), "{tex}");
        assert!(!tex.contains("MergeMark") && !tex.contains("mergemark_logo"), "no branding unless asked: {tex}");
        opts.calculator = Calculator::Unstated;
        opts.branding = true;
        let tex = question_paper_latex(&qs, &opts).unwrap();
        assert!(!tex.contains("Calculators"), "{tex}");
        assert!(tex.contains("Made with MergeMark") && tex.contains("mergemark_logo"), "{tex}");
    }

    /// The cover is set out as Edexcel's: the details box with the
    /// candidate's names and numbers, the paper's title, time, reference and
    /// subject, "You must have" and the Total Marks box; then instructions,
    /// information and advice. No examiner's grid (Edexcel prints none).
    #[test]
    fn the_cover_is_set_out_as_edexcels() {
        let qs = [question("Find $x$. **[3 marks]**", 3, "Maths"), question("Find $y$. **[4 marks]**", 4, "Maths")];
        let mut opts = options(Layout::ALevel);
        opts.paper_reference = "9FM0/01".into();
        opts.school = "Sutton Grammar School".into();
        let tex = question_paper_latex(&qs, &opts).unwrap();
        for part in ["Please check the examination details below before entering your candidate information", "Candidate surname", "Other names", "Centre Number", "Candidate Number", "Paper\\\\[-1pt]reference", "9FM0/01", "Sutton Grammar School", "You must have:", "Total Marks", "There are 2 questions in this question paper. The total mark for this paper is 7."] {
            assert!(tex.contains(part), "{part}: {tex}");
        }
        assert!(!tex.contains("examiner"), "{tex}");
        opts.paper_reference.clear();
        let tex = question_paper_latex(&qs, &opts).unwrap();
        assert!(!tex.contains("reference}"), "no reference box without a reference: {tex}");
    }

    /// A level answer lines are ruled as Edexcel rules them, 7.05 mm apart,
    /// evenly to the foot of each page; pages are added for the marks, and
    /// only a continuation page is headed.
    #[test]
    fn a_level_lines_are_ruled_as_edexcels() {
        let tex = question_paper_latex(&[question("Prove it. **[11 marks]**", 11, "Maths")], &options(Layout::ALevel)).unwrap();
        assert!(tex.contains("\\xleaders\\vbox to 7.05mm") && tex.contains("\\pagegoal"), "{tex}");
        assert!(!tex.contains("\\leaders\\vbox to 8mm"), "{tex}");
        // A page of lines a question runs on to keeps them: glue at the top of a
        // page is dropped, so the fill starts with a rule of no height.
        assert!(tex.contains("\\newcommand{\\filllines}{\\par\\hrule height 0pt\\relax\\xleaders"), "{tex}");
        assert!(tex.contains("\\lhead{\\ifnum\\value{page}>\\value{qstart}"), "only continuation pages are headed: {tex}");
    }

    /// A question that opens with its figure keeps its number, beside the
    /// figure's top.
    #[test]
    fn a_question_opening_with_a_figure_keeps_its_number() {
        let qs = [question("![Diagram](C:/d/fig.png)\n\nFigure 3\nA plank rests against a wall. **[3 marks]**", 3, "Maths")];
        let tex = question_paper_latex(&qs, &options(Layout::ALevel)).unwrap();
        assert!(tex.contains("\\item\\relax \\hfill\\raisebox{\\dimexpr-\\height+\\ht\\strutbox\\relax}{\\includegraphics[width=0.75\\linewidth]{C:/d/fig.png}}"), "{tex}");
        assert!(tex.contains("Figure 1"), "{tex}");
    }
}
