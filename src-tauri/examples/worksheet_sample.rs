//! Writes the LaTeX of a question paper made from imported cards, as the
//! worksheet screen would compile it, to look at its layout.
//!
//! ```text
//! cargo run --example worksheet_sample -- <out.tex> <gcse|aLevel|questionSheet> <cover|nocover> <cards.json>:<n>,<n> ...
//! ```
//! Each cards JSON is an import run's (`*_cards.json`); the numbers are its
//! questions, in the order they go on the paper. A card's subject is taken
//! from its file's name.

use mergemark_lib::worksheet::{question_paper_latex, Calculator, Layout, PaperOptions, PaperQuestion};

#[derive(serde::Deserialize)]
struct Card {
    question_number: Option<i64>,
    content: String,
    marks: i32,
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, layout, cover, papers @ ..] = args.as_slice() else {
        return Err("usage: worksheet_sample <out.tex> <gcse|aLevel|questionSheet> <cover|nocover> <cards.json>:<n>,<n> ...".into());
    };
    let mut questions = Vec::new();
    for paper in papers {
        let (file, numbers) = paper.rsplit_once(':').ok_or("each paper is <cards.json>:<n>,<n>")?;
        let cards: Vec<Card> = serde_json::from_slice(&std::fs::read(file).map_err(|e| format!("{file}: {e}"))?).map_err(|e| e.to_string())?;
        let subject = if file.contains("Math") || file.contains("math") { "Mathematics" } else { "Science" };
        for n in numbers.split(',') {
            let n: i64 = n.parse().map_err(|_| format!("{n}: not a number"))?;
            let card = cards.iter().find(|c| c.question_number == Some(n)).ok_or(format!("{file}: no question {n}"))?;
            questions.push(PaperQuestion { content: card.content.clone(), marks: card.marks, subject: subject.into(), math_snippet: String::new(), is_code: false });
        }
    }
    let opts = PaperOptions {
        title: "Mock examination".into(),
        subject: "GCSE Combined Science".into(),
        school: "Sutton Grammar School".into(),
        minutes: None,
        instructions: vec!["Use black ink or ball-point pen.".into(), "Fill in the boxes at the top of this page with your name, centre number and candidate number.".into(), "Answer all questions.".into(), "Answer the questions in the spaces provided.".into(), "You must show all your working.".into()],
        cover: cover == "cover",
        layout: Layout::from_name(Some(layout)),
        calculator: Calculator::Allowed,
        you_must_have: "Ruler, protractor, calculator.".into(),
        branding: false,
        paper_reference: "9MA0/01".into(),
    };
    std::fs::write(out, question_paper_latex(&questions, &opts)?).map_err(|e| e.to_string())
}
