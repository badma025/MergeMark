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

fn latex_text(s: &str) -> String {
    crate::validate::sanitize_for_latex(s)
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
    t.push_str(match opts.layout {
        Layout::Gcse => GCSE_SPACE,
        Layout::ALevel => A_LEVEL_SPACE,
        Layout::QuestionSheet => SHEET_SPACE,
    });
    t.push_str("\\pagestyle{fancy}\n\\fancyhf{}\n");
    t.push_str(&format!("\\lhead{{\\footnotesize\\textcolor{{brandgray}}{{\\textbf{{{header_title}}}}}}}\n"));
    if opts.layout == Layout::ALevel {
        t.push_str("\\chead{\\small\\textbf{\\ifnum\\value{page}>\\value{qstart}\\ifx\\currentq\\empty\\else Question \\currentq\\ continued\\fi\\fi}}\n");
    }
    t.push_str("\\rhead{\\footnotesize\\textcolor{brandgray}{\\textbf{Page \\thepage\\ of \\pageref{LastPage}}}}\n");
    t.push_str("\\renewcommand{\\headrulewidth}{0.5pt}\n");
    t.push_str("\\renewcommand{\\headrule}{\\hbox to\\headwidth{\\color{lightborder}\\leaders\\hrule height \\headrulewidth\\hfill}}\n");
    if opts.branding {
        t.push_str("\\lfoot{\\scriptsize\\textcolor{gray!60}{Made with MergeMark}}\n");
    }
    t.push_str("\\rfoot{\\footnotesize\\textbf{Turn over}}\n");
    t.push_str("\\fancypagestyle{cover}{\\fancyhf{}\\renewcommand{\\headrulewidth}{0pt}\\rfoot{\\footnotesize\\textbf{Turn over}}}\n");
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

#[allow(clippy::too_many_arguments)]
fn cover(t: &mut String, questions: &[PaperQuestion], opts: &PaperOptions, title: &str, subject: &str, school: &str, minutes: u32, total: i32, calculator_line: Option<&str>) {
    t.push_str("\\begin{titlepage}\n\\thispagestyle{cover}\n\\noindent\n");
    // Who the paper is for: the candidate's names and numbers.
    t.push_str("\\begin{mdframed}[linewidth=0.8pt, linecolor=branddark, innertopmargin=8pt, innerbottommargin=10pt, innerleftmargin=10pt, innerrightmargin=10pt]\n");
    t.push_str("{\\footnotesize Please write clearly in block capitals.}\\\\[0.3cm]\n");
    t.push_str("\\begin{tabularx}{\\linewidth}{@{}l X l X@{}}\n\\textbf{Surname} & \\makebox[\\linewidth]{\\hrulefill} & \\textbf{Other names} & \\makebox[\\linewidth]{\\hrulefill} \\\\[0.5cm]\n\\end{tabularx}\n");
    t.push_str("\\textbf{Centre number} \\ \\centreboxes \\hfill \\textbf{Candidate number} \\ \\candidateboxes\n\\end{mdframed}\n\\vspace{0.5cm}\n\n");
    // What the paper is.
    t.push_str("\\noindent\\begin{minipage}[t]{0.68\\linewidth}\n");
    if !school.is_empty() {
        t.push_str(&format!("{{\\large\\textbf{{{school}}}}}\\\\[0.2cm]\n"));
    }
    if !subject.is_empty() {
        t.push_str(&format!("{{\\LARGE\\textbf{{{subject}}}}}\\\\[0.15cm]\n"));
    }
    t.push_str(&format!("{{\\Large {title}}}\\\\[0.4cm]\n"));
    t.push_str(&format!("\\textbf{{Time}} \\quad {}\n", time_in_words(minutes)));
    t.push_str("\\end{minipage}\\hfill\n");
    if opts.branding {
        t.push_str("\\begin{minipage}[t]{0.28\\linewidth}\\raggedleft\\includegraphics[height=1.2cm]{mergemark_logo.png}\\end{minipage}\n");
    }
    t.push_str("\n\\vspace{0.5cm}\n\\noindent\n");
    // The equipment line, beside the box the total is written in.
    t.push_str("\\begin{minipage}[t]{0.78\\linewidth}\n");
    if !opts.you_must_have.trim().is_empty() {
        t.push_str(&format!(
            "\\fbox{{\\parbox{{\\dimexpr\\linewidth-2\\fboxsep-2\\fboxrule}}{{\\small\\textbf{{You must have:}} {}}}}}\n",
            latex_text(opts.you_must_have.trim())
        ));
    }
    t.push_str("\\end{minipage}\\hfill\n");
    t.push_str("\\fbox{\\parbox[t][1.6cm]{2.6cm}{\\centering\\footnotesize Total Marks}}\n\n\\vspace{0.6cm}\n");
    // Instructions, information and advice, as the boards set them out.
    t.push_str("\\noindent\\textbf{\\large Instructions}\n\\begin{itemize}\n");
    for line in &opts.instructions {
        if !line.trim().is_empty() {
            t.push_str(&format!("\\item\\relax {}\n", latex_text(line.trim())));
        }
    }
    if let Some(line) = calculator_line {
        t.push_str(&format!("\\item\\relax {line}\n"));
    }
    t.push_str("\\end{itemize}\n\\noindent\\textbf{\\large Information}\n\\begin{itemize}\n");
    t.push_str(&format!("\\item The total mark for this paper is {total}.\n"));
    t.push_str("\\item The marks for \\textbf{each} question are shown in brackets -- use this as a guide as to how much time to spend on each question.\n\\end{itemize}\n");
    t.push_str("\\noindent\\textbf{\\large Advice}\n\\begin{itemize}\n\\item Read each question carefully before you start to answer it.\n\\item Try to answer every question.\n\\item Check your answers if you have time at the end.\n\\end{itemize}\n\\vfill\n");
    // The examiner's grid, where it fits across the page.
    if questions.len() <= 20 {
        t.push_str("\\begin{center}\n\\footnotesize\\textbf{For examiner's use}\\\\[0.15cm]\n\\begin{tabular}{|l|");
        for _ in questions {
            t.push_str(">{\\centering\\arraybackslash}p{0.55cm}|");
        }
        t.push_str(">{\\centering\\arraybackslash}p{1.0cm}|}\n\\hline\nQuestion & ");
        for i in 1..=questions.len() {
            t.push_str(&format!("{i} & "));
        }
        t.push_str("Total \\\\\n\\hline\nMarks & ");
        for q in questions {
            t.push_str(&format!("{} & ", q.marks));
        }
        t.push_str(&format!("{total} \\\\\n\\hline\nScore & "));
        for _ in questions {
            t.push_str(" & ");
        }
        t.push_str(" \\\\\n\\hline\n\\end{tabular}\n\\end{center}\n");
    }
    t.push_str("\\end{titlepage}\n");
}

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

const PREAMBLE: &str = r"\documentclass[11pt,a4paper]{article}
\usepackage[T1]{fontenc}
\usepackage[top=2.0cm, bottom=2.4cm, left=2.0cm, right=2.0cm, headheight=24pt, headsep=0.6cm, footskip=1.1cm]{geometry}
\usepackage{amsmath, amssymb, mathtools, bm, microtype, graphicx, xcolor, mdframed, parskip, enumitem, tabularx, lastpage, needspace, array}
\usepackage[scaled=0.92]{helvet}
\renewcommand{\familydefault}{\sfdefault}
\usepackage{fancyhdr}
\definecolor{branddark}{HTML}{0F172A}
\definecolor{brandgray}{HTML}{475569}
\definecolor{lightborder}{HTML}{CBD5E1}
\definecolor{ruledline}{HTML}{A0A0A0}
% Ticks, crosses and boxes that questions print: Tick (✓) one box.
\DeclareUnicodeCharacter{2713}{\ensuremath{\checkmark}}
\DeclareUnicodeCharacter{2714}{\ensuremath{\checkmark}}
\DeclareUnicodeCharacter{2717}{\ensuremath{\times}}
\DeclareUnicodeCharacter{2610}{\ensuremath{\square}}
\DeclareUnicodeCharacter{25A1}{\ensuremath{\square}}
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
% Two ruled lines a mark (at least eight), then lines to the foot of the
% page. The last two lines go with the total, so it never stands alone on
% a page; the filling lines start where the question's text does.
\makeatletter
\newcommand{\fillline}{\hbox to\textwidth{\hskip\@totalleftmargin\hbox to\linewidth{\ruledline}\hss}}
\makeatother
\newcommand{\questionlines}[1]{\answerlines{\ifnum#1<5 6\else\numexpr2*#1-2\relax\fi}{\ruledline}%
  \needspace{3.8cm}\answerlines{2}{\ruledline}%
  \leaders\vbox to 8mm{\vfill\fillline}\vfill}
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
        assert!(!tex.contains("\\clearpage"), "GCSE questions follow one another: {tex}");
    }

    /// The A level layout starts each question on a page, heads a page it
    /// runs on to "Question N continued", and sizes its lines to the marks.
    #[test]
    fn an_a_level_paper_gives_each_question_its_pages() {
        let qs = [question("Find $x$. **[3 marks]**", 3, "A Level Mathematics (Edexcel)"), question("Prove it. **[11 marks]**", 11, "A Level Mathematics (Edexcel)")];
        let tex = question_paper_latex(&qs, &options(Layout::ALevel)).unwrap();
        assert_eq!(tex.matches("\\clearpage").count(), 2, "{tex}");
        assert!(tex.contains("\\gdef\\currentq{2}") && tex.contains("Question \\currentq\\ continued"), "{tex}");
        assert!(tex.contains("\\questionlines{11}"), "{tex}");
        assert!(!tex.contains("Question 2 continued"), "no fixed blank continuation pages: {tex}");
    }

    /// The ticks and boxes questions print ("Tick (✓) one box") are
    /// characters pdflatex knows, not errors that drop them from the paper.
    #[test]
    fn ticks_and_boxes_are_typeset() {
        let tex = question_paper_latex(&[question("Tick (✓) one box. ☐ □ ✗ ✔ **[1 mark]**", 1, "Physics")], &options(Layout::Gcse)).unwrap();
        for code in ["2713", "2714", "2717", "2610", "25A1"] {
            assert!(tex.contains(&format!("\\DeclareUnicodeCharacter{{{code}}}")), "{code}");
        }
    }

    /// A part answered by ticking a box has its marks but no writing lines.
    #[test]
    fn a_tick_box_part_gets_no_writing_lines() {
        let qs = [question("(a) Which is a vector?\n\n**[1 mark]**\nTick (✓) one box.\nmass\nforce\n\n(b) Explain why.\n\n**[2 marks]**", 3, "GCSE Physics")];
        let tex = question_paper_latex(&qs, &options(Layout::Gcse)).unwrap();
        assert!(tex.contains("\\markonly{1}") && tex.contains("\\partmark{2}"), "{tex}");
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
        assert!(tex.contains("\\textbf{You must have:} Ruler, protractor"), "{tex}");
        assert!(tex.contains("1 hour 30 minutes") && tex.contains("Advice") && tex.contains("Total Marks"), "{tex}");
        assert!(!tex.contains("MergeMark") && !tex.contains("mergemark_logo"), "no branding unless asked: {tex}");
        opts.calculator = Calculator::Unstated;
        opts.branding = true;
        let tex = question_paper_latex(&qs, &opts).unwrap();
        assert!(!tex.contains("Calculators"), "{tex}");
        assert!(tex.contains("Made with MergeMark") && tex.contains("mergemark_logo"), "{tex}");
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
