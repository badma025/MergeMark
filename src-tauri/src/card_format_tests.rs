//! What a student reads on imported cards, checked on whole papers.
//!
//! Each test imports one paper as the app does and compares some of its
//! cards with what the page prints. The papers are the ones the blind audits
//! found the faults on (docs/CARD_FORMAT_1_0_PLAN.md); every expectation here
//! failed before its fault was fixed.

use crate::pdf_render;
use crate::pipeline::{run_question_pipeline, NullProgress, PipelineConfig};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct Card {
    number: u32,
    marks: i32,
    /// How many pictures the card shows, where that is part of the fault.
    pictures: Option<usize>,
    has: &'static [&'static str],
    lacks: &'static [&'static str],
}

/// Import `paper` and hold its cards against `expected`, reporting every
/// difference at once.
fn check(paper: &str, expected: &[Card]) {
    let Some(path) = crate::test_support::corpus_paper(paper) else { return };
    let (pages, figures, evidence) = {
        let _guard = pdf_render::pdfium_test_lock();
        let Some(pages) = crate::test_support::pdfium(pdf_render::render_pdf_pages(&path), paper) else { return };
        let Some(figures) = crate::test_support::pdfium(pdf_render::detect_pdf_figures(&path), paper) else { return };
        (pages, figures, pdf_render::load_import_evidence(&path))
    };
    let pictures = std::env::temp_dir().join(format!("mm-card-format-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&pictures).expect("a folder for the pictures");
    let mut config = PipelineConfig::new(paper.into(), "Physics".into(), "A-Level Physics".into(), Some(path.clone()));
    config.layout_evidence = evidence.map(Arc::new);
    config.diagrams_dir = Some(pictures.clone());
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let (built, _) = {
        let _guard = pdf_render::pdfium_test_lock();
        runtime.block_on(run_question_pipeline(&pages, &figures, &config, &NullProgress, &AtomicBool::new(false))).expect("the import runs")
    };
    std::fs::remove_dir_all(&pictures).ok();
    let mut wrong = Vec::new();
    for want in expected {
        let q = want.number;
        let Some(card) = built.iter().find(|b| b.question_number == q) else {
            wrong.push(format!("Q{q}: no card"));
            continue;
        };
        // The card as it is stored.
        let text = crate::sanitize::sanitize_placed_content(&card.content, card.question_number);
        if card.marks != want.marks {
            wrong.push(format!("Q{q}: {} marks, not {}", card.marks, want.marks));
        }
        let shown = text.matches("![").count();
        if want.pictures.is_some_and(|n| n != shown) {
            wrong.push(format!("Q{q}: {shown} pictures, not {}", want.pictures.unwrap_or_default()));
        }
        wrong.extend(want.has.iter().filter(|s| !text.contains(**s)).map(|s| format!("Q{q} lacks {s:?}")));
        wrong.extend(want.lacks.iter().filter(|s| text.contains(**s)).map(|s| format!("Q{q} still has {s:?}")));
    }
    assert!(wrong.is_empty(), "{paper}:\n{}", wrong.join("\n"));
}

/// Reaction arrows drawn as vectors, structures and charts kept out of the text, no answer label.
#[test]
fn chemistry_al_ocrb_p1_jun2022() {
    check("papers/used/Chemistry_AL_OCRB_P1_Jun2022.pdf", &[
        Card { number: 3, marks: 1, pictures: Some(1), has: &[], lacks: &["Your answer", "4000"] },
        Card { number: 5, marks: 1, pictures: Some(0), has: &[r"2\text{At}^{-} \rightarrow \text{At}_2", r"\mathrm{I}_2 + \mathrm{F}_2 \rightarrow$ 2IF"], lacks: &[r"\qquad", "Your answer"] },
        Card { number: 10, marks: 1, pictures: Some(0), has: &[r"3\mathrm{H}_2(\mathrm{g}) \rightleftharpoons 2\text{NH}_3(\mathrm{g})"], lacks: &["Your answer"] },
        Card { number: 15, marks: 1, pictures: Some(1), has: &[], lacks: &["Relative intensity"] },
        Card { number: 25, marks: 1, pictures: Some(2), has: &[], lacks: &["Compound X\n", "O O 2"] },
    ]);
}

/// Ticks in the text, gaps in a sentence, page notices.
#[test]
fn computerscience_gcse_cie_p1_2023() {
    check("papers/used/ComputerScience_GCSE_CIE_P1_2023.pdf", &[
        Card { number: 1, marks: 11, pictures: Some(1), has: &["Tick (✓) **one** box"], lacks: &[] },
        Card { number: 4, marks: 4, pictures: Some(0), has: &["which is run on the ........................................................................ ."], lacks: &[] },
        Card { number: 7, marks: 4, pictures: Some(0), has: &[], lacks: &["Permission to reproduce", "UCLES"] },
        Card { number: 10, marks: 14, pictures: Some(0), has: &[], lacks: &["Permission to reproduce", "UCLES"] },
    ]);
}

/// A scenario set once for two questions, and which question it belongs to.
#[test]
fn law_al_ocr_p1_2023() {
    check("papers/used/Law_AL_OCR_P1_2023.pdf", &[
        Card { number: 2, marks: 8, pictures: Some(0), has: &[], lacks: &["Answer Question 3"] },
        Card { number: 6, marks: 20, pictures: Some(0), has: &["Yana is in a coffee shop.", "Advise whether "], lacks: &["Darcie"] },
        Card { number: 7, marks: 20, pictures: Some(0), has: &[], lacks: &["Yana", "Darcie"] },
        Card { number: 9, marks: 20, pictures: Some(0), has: &["Darcie breaks into Emma’s house"], lacks: &["Yana"] },
    ]);
}

/// The set text above the question, and marks printed for the section.
#[test]
fn englishlit_al_eduqas_c1_2023() {
    check("papers/used/EnglishLit_AL_Eduqas_C1_2023.pdf", &[
        Card { number: 1, marks: 60, pictures: Some(0), has: &["**Geoffrey Chaucer**: ***The Merchant’s Prologue and Tale***"], lacks: &[] },
        Card { number: 6, marks: 60, pictures: Some(0), has: &["Thomas Hardy", "T. S. Eliot"], lacks: &[] },
    ]);
}

/// Play extracts with line numbers, verse lines and speakers.
#[test]
fn englishlit_al_cie_p1_2022() {
    check("papers/used/EnglishLit_AL_CIE_P1_2022.pdf", &[
        Card { number: 1, marks: 25, pictures: Some(0), has: &["**ARTHUR MILLER**: ***All My Sons***", "**Either (a)**", "**Or (b)**"], lacks: &[] },
        Card { number: 2, marks: 25, pictures: Some(0), has: &["\n5 │ *Don John*:\u{2003}\u{2003}Any bar, any cross", "\n10 │ \u{2003}\u{2003}appear in me.\n", "*Borachio*:\u{2003}\u{2003}Yea, my lord, but I can cross it.\n"], lacks: &[] },
        // Names with a colon, and a speech that ends a line another began.
        Card { number: 4, marks: 25, pictures: Some(0), has: &["\n40 │ *De Flores*:\u{2003}\u{2003}My lord your father charg’d me to deliver\n\u{2003}\u{2003}A message to you.\n*Beatrice*:\u{2003}\u{2003}\u{2003}", "*Beatrice*:\u{2003}\u{2003}Thy business? What’s thy business?\n"], lacks: &[] },
    ]);
}

/// Options set out as a table.
#[test]
fn economics_al_cie_p3_2023() {
    check("papers/used/Economics_AL_CIE_P3_2023.pdf", &[
        Card { number: 2, marks: 1, pictures: None, has: &["\n- [MCQ:A] ", "\n- [MCQ:D] "], lacks: &[] },
        Card { number: 8, marks: 1, pictures: None, has: &["\n- [MCQ:A] ", "\n- [MCQ:D] "], lacks: &[] },
        Card { number: 14, marks: 1, pictures: Some(1), has: &["\n- [MCQ:A] ", "\n- [MCQ:D] "], lacks: &[] },
    ]);
}

/// A truth table, ticks from a symbol font, a list set beside its answers.
#[test]
fn computerscience_gcse_eduqas_c1_2024() {
    check("papers/used/ComputerScience_GCSE_Eduqas_C1_2024.pdf", &[
        Card { number: 1, marks: 9, pictures: Some(0), has: &["Tick (✓)"], lacks: &[] },
        Card { number: 2, marks: 3, pictures: Some(0), has: &["| `1` | `1` | `1` |\n\n(b) Tick", "| `1` | `1` | `0` |\n\n| Input || Output |\n", "| X | Y |  |"], lacks: &[] },
        Card { number: 9, marks: 8, pictures: Some(0), has: &["MEMORY INSPECTOR", "STATEMENT COMPLETION"], lacks: &["\nINSPECTOR", "\nCOMPLETION"] },
        Card { number: 12, marks: 8, pictures: Some(0), has: &["Voice-driven"], lacks: &[] },
        Card { number: 14, marks: 8, pictures: Some(1), has: &[], lacks: &[] },
    ]);
}

/// Arrows from a symbol font, marks for a whole answer, the footer.
#[test]
fn chemistry_gcse_wjec_u1f_jun2022() {
    check("papers/used/Chemistry_GCSE_WJEC_U1F_Jun2022.pdf", &[
        Card { number: 1, marks: 7, pictures: None, has: &[r"\rightarrow"], lacks: &["WJEC CBAC"] },
        Card { number: 5, marks: 12, pictures: Some(3), has: &["Complete the order of hardness"], lacks: &["D  C"] },
        Card { number: 7, marks: 10, pictures: Some(2), has: &["Plot the results from the table on the grid"], lacks: &[] },
        Card { number: 8, marks: 6, pictures: Some(0), has: &[], lacks: &[] },
    ]);
}

/// A match-up as one picture, and ticks.
#[test]
fn biology_gcse_ocrb_p4h_jun2023() {
    check("papers/used/Biology_GCSE_OCRB_P4H_Jun2023.pdf", &[
        Card { number: 4, marks: 7, pictures: Some(8), has: &["Tick (✓)"], lacks: &["Ciliary muscle", "Cornea"] },
    ]);
}

/// Empty axes to sketch on, and web addresses across a line end.
#[test]
fn economics_gcse_edexceligcse_p1_jan2023() {
    check("papers/used/Economics_GCSE_EdexcelIGCSE_P1_Jan2023.pdf", &[
        Card { number: 3, marks: 20, pictures: Some(1), has: &["/ps44m-to-be-spent-on-flood-defences-in-hebden-bridge-3327606)"], lacks: &["\nPrice\n"] },
        // A pie chart with its key down its side.
        Card { number: 2, marks: 20, pictures: Some(1), has: &["Figure 2"], lacks: &["Firm 1\n", "Firm 5"] },
    ]);
}

/// A numbered source and its questions.
#[test]
fn economics_al_eduqas_c2_2022() {
    check("papers/used/Economics_AL_Eduqas_C2_2022.pdf", &[
        // (The forecasters of Figure 2 stand at the ends of its arrows.)
        Card { number: 1, marks: 40, pictures: Some(6), has: &[" 5 │ "], lacks: &["S&P"] },
        Card { number: 2, marks: 40, pictures: None, has: &[], lacks: &[] },
    ]);
}

/// A passage with accents set as text, under its title.
#[test]
fn spanish_gcse_edexcel_3h_2019() {
    check("papers/used/Spanish_GCSE_Edexcel_3H_2019.pdf", &[
        Card { number: 2, marks: 4, pictures: Some(0), has: &["*El camino*", "los once años Daniel iría a la ciudad para continuar sus estudios superiores"], lacks: &[] },
        Card { number: 6, marks: 5, pictures: Some(0), has: &["Tourism in the Dominican Republic"], lacks: &[] },
        Card { number: 9, marks: 5, pictures: Some(0), has: &["El desempleo juvenil en España"], lacks: &[] },
    ]);
}

/// A title set above the question, and labels of its parts.
#[test]
fn french_gcse_edexcel_3h_2023() {
    check("papers/used/French_GCSE_Edexcel_3H_2023.pdf", &[
        Card { number: 1, marks: 3, pictures: Some(0), has: &["Grandfathers’ day", "When exactly", "In what way"], lacks: &[] },
        Card { number: 2, marks: 4, pictures: Some(0), has: &["children’s"], lacks: &[] },
    ]);
}

/// Questions numbered A1, A2, B1.
#[test]
fn englishlang_gcse_wjec_u3_2019() {
    check("papers/used/EnglishLang_GCSE_WJEC_U3_2019.pdf", &[
        Card { number: 1, marks: 1, pictures: Some(0), has: &["Text A", "How many tonnes of plastic"], lacks: &["Extraction incomplete", "A2."] },
        Card { number: 6, marks: 5, pictures: Some(0), has: &["Text C", "In your own words, summarise the reasons"], lacks: &["Extraction incomplete"] },
        Card { number: 10, marks: 5, pictures: Some(0), has: &["Text E"], lacks: &["Extraction incomplete", "B1."] },
    ]);
}

/// Sources printed in the booklet and above the question.
#[test]
fn history_gcse_edexcel_p3_2022() {
    check("papers/used/History_GCSE_Edexcel_P3_2022.pdf", &[
        Card { number: 1, marks: 4, pictures: Some(0), has: &["What a transformation"], lacks: &[] },
        Card { number: 2, marks: 12, pictures: Some(0), has: &["• kulaks\n• Five-Year Plans\n"], lacks: &[] },
        Card { number: 3, marks: 36, pictures: Some(0), has: &["**Source B**: From ‘On the Death of Lenin’"], lacks: &[r"= \mathbf{4}"] },
    ]);
}

/// Totals and notices.
#[test]
fn physics_gcse_cie_p3_jun2023() {
    check("papers/used/Physics_GCSE_CIE_P3_Jun2023.pdf", &[
        Card { number: 3, marks: 5, pictures: Some(1), has: &[], lacks: &["[Total:", "Permission"] },
        Card { number: 12, marks: 7, pictures: Some(1), has: &[], lacks: &["[Total:", "Permission"] },
    ]);
}

/// Extracts shared out to the questions that use them, a bar chart, line numbers.
#[test]
fn economics_al_edexcelb_p2_2023() {
    check("papers/used/Economics_AL_EdexcelB_P2_2023.pdf", &[
        Card { number: 1, marks: 60, pictures: Some(2), has: &[" 5 │ ", "March 2022 (2015 = 100)"], lacks: &["Extract E"] },
        Card { number: 2, marks: 20, pictures: Some(0), has: &["Extract E"], lacks: &["Extract A", "Extract H"] },
        Card { number: 3, marks: 20, pictures: Some(0), has: &["Extract H"], lacks: &["Extract E"] },
    ]);
}

/// Lettered lines in a table, a bold heading.
#[test]
fn french_al_edexcel_p1_2024() {
    check("papers/used/French_AL_Edexcel_P1_2024.pdf", &[
        Card { number: 4, marks: 12, pictures: Some(0), has: &["Passage 4(a) –"], lacks: &[] },
        Card { number: 6, marks: 4, pictures: Some(0), has: &["\n| B | L’Institut"], lacks: &[] },
    ]);
}

/// A source from the booklet, and the headings over a choice.
#[test]
fn politics_al_edexcel_p2_2024() {
    check("papers/used/Politics_AL_Edexcel_P2_2024.pdf", &[
        Card { number: 1, marks: 30, pictures: Some(0), has: &["*Source 1 (a) explores the role of the unelected House of Lords in UK democracy*"], lacks: &[] },
        Card { number: 2, marks: 30, pictures: Some(0), has: &["EITHER\n"], lacks: &["AND EITHER"] },
    ]);
}

/// Parts numbered past nine.
#[test]
fn business_gcse_aqa_81322_qp_jun23() {
    check("papers/used/Business_GCSE__AQA-81322-QP-JUN23.pdf", &[
        Card { number: 1, marks: 20, pictures: Some(0), has: &["\n**01.10** ", "\n**01.11** ", "\n**01.12** "], lacks: &["0 1 . 1"] },
    ]);
}

/// Fractions side by side.
#[test]
fn maths_gcse_ocr_p4h_jun2022() {
    check("papers/used/Maths_GCSE_OCR_P4H_Jun2022.pdf", &[
        Card { number: 2, marks: 2, pictures: Some(0), has: &[r"$\frac{270}{2.5^{2}} - \frac{4.6 + 17.2}{8.4 - 6.8}$"], lacks: &[] },
    ]);
}

/// A standard cell potential in a fraction.
#[test]
fn chemistry_a_level_past_papers_edexcel_june_2022_qp_paper_1_edexcel_chemistry_a_level() {
    check("papers/used/Chemistry_A-level_Past-Papers_Edexcel__June_2022_QP_-_Paper_1_Edexcel_Chemistry_A-level.pdf", &[
        Card { number: 3, marks: 9, pictures: None, has: &[r"$1\mathrm{s}^{2}$....."], lacks: &[] },
        Card { number: 8, marks: 13, pictures: None, has: &[r"\frac{nE_{\text{cell}}^{\ominus}F}{RT}"], lacks: &[] },
    ]);
}

/// A function given in pieces, sums of squares.
#[test]
fn maths_a_level_papers_wjec_further_june_2024_qp_unit_2_wjec_further_maths_as_level() {
    check("papers/used/Maths_A-level_Papers_WJEC-Further__June_2024_QP_-_Unit_2_WJEC_Further_Maths_AS-level.pdf", &[
        Card { number: 2, marks: 13, pictures: Some(0), has: &[r"\begin{cases}0 & \mathrm{x} < -2 \\ \frac{\mathrm{x} + 2}{5} & -2\leqslant\mathrm{x} < 1 \\"], lacks: &[] },
        Card { number: 4, marks: 12, pictures: Some(1), has: &["S_{xx} = 11503.91304"], lacks: &[] },
    ]);
}

/// Gaps in statements to complete.
#[test]
fn maths_gcse_past_papers_aqa_june_2024_qp() {
    check("papers/used/Maths_GCSE_Past-Papers_AQA__June_2024_QP.pdf", &[
        Card { number: 5, marks: 4, pictures: Some(2), has: &["The value of the $y$-intercept is __________", "$C ( 0$ , __________ )"], lacks: &[] },
    ]);
}

/// The blanks of a formula to complete, typed as underscores.
#[test]
fn chemistry_gcse_past_papers_aqa_june_2022_qp() {
    check("papers/used/Chemistry_GCSE_Past-Papers_AQA__June_2022_QP.pdf", &[
        Card { number: 6, marks: 8, pictures: Some(3), has: &[r"\mathrm{C}_{\square} \mathrm{H}_{\square}"], lacks: &[] },
    ]);
}

/// A table to complete whose lines are pictures one pixel wide.
#[test]
fn maths_a_level_papers_cie_june_2019_v1_qp_s1() {
    check("papers/used/Maths_A-level_Papers_CIE__June_2019_(v1)_QP_-_S1.pdf", &[
        Card { number: 6, marks: 7, pictures: Some(0), has: &["| Probability | 0.64 |  |  |"], lacks: &[] },
    ]);
}

/// An error interval to complete.
#[test]
fn nov_2024_qp() {
    check("papers/used/Nov 2024 QP.pdf", &[
        Card { number: 7, marks: 2, pictures: Some(0), has: &[r"__________ $\leqslant t <$ __________"], lacks: &[] },
    ]);
}

/// A table to complete whose rows are named after them.
#[test]
fn computer_science_a_level_past_papers_eduqas_june_2023_qp_component_2_eduqas_computer_science_a_level() {
    check("papers/used/Computer-Science_A-level_Past-Papers_Eduqas__June_2023_QP_-_Component_2_Eduqas_Computer_Science_A-level.pdf", &[
        Card { number: 8, marks: 13, pictures: Some(0), has: &["|  |  |  |  |  |  |  |  |  | Shift 1 |"], lacks: &[] },
    ]);
}

/// Gaps in statements to complete, and the tick asked for.
#[test]
fn chemistry_gcse_past_papers_aqa_june_2024_qp() {
    check("papers/used/Chemistry_GCSE_Past-Papers_AQA__June_2024_QP.pdf", &[
        Card { number: 7, marks: 10, pictures: None, has: &["Tick (✓) **two** boxes.", "The substance added to the limestone is __________ ."], lacks: &[] },
    ]);
}

/// A play with its line numbers, and a choice of set texts.
#[test]
fn english_literature_a_level_past_papers_ocr_november_2021_qp_paper_1_english_literature_ocr_a_level() {
    check("papers/used/English-Literature_A-level_Past-Papers_OCR__November_2021_QP_-_Paper_1_English_Literature_OCR_A-level.pdf", &[
        // Speeches under a name with a number, and over the page.
        Card { number: 1, marks: 30, pictures: Some(0), has: &["\n5 │ ", "\n1 **SENATOR**\u{2003}\u{2003}Marcius, ’tis true that you have lately told us:\n\u{2003}\u{2003}The Volsces are in arms.", "\n\u{2003}\u{2003}Your valour puts well forth; pray follow."], lacks: &[] },
        // One that goes on after a direction, and scenes in prose.
        Card { number: 3, marks: 30, pictures: Some(0), has: &["*Re-enter MARIANA*.\n\n\u{2003}\u{2003}I pray you be acquainted with this maid;"], lacks: &[] },
        Card { number: 6, marks: 30, pictures: Some(0), has: &["\n\u{2003}\u{2003}sure care’s an enemy to life.", "**SIR ANDREW**\u{2003}\u{2003}Bless you, fair shrew."], lacks: &["**SIR ANDREW** "] },
        Card { number: 7, marks: 30, pictures: Some(0), has: &["| Drama | Poetry |", "| Christopher Marlowe: *Edward II* | Geoffrey Chaucer: *The Merchant’s Prologue and Tale* |"], lacks: &[] },
    ]);
}

/// Inequality signs drawn as vectors, a vector under its arrow.
#[test]
fn maths_a_level_c4_papers_edexcel_january_2011_qp() {
    check("papers/used/Maths_A-level_C4_Papers-Edexcel__January_2011_QP.pdf", &[
        Card { number: 2, marks: 5, pictures: Some(0), has: &[r"$t \geqslant 0$"], lacks: &[] },
        Card { number: 3, marks: 12, pictures: Some(0), has: &["where $x >1$"], lacks: &[] },
        Card { number: 4, marks: 10, pictures: Some(0), has: &[r"\overrightarrow{AB}"], lacks: &[] },
        Card { number: 5, marks: 13, pictures: Some(0), has: &[r"| x| < \frac{2}{3}"], lacks: &[] },
        Card { number: 6, marks: 15, pictures: None, has: &["t > 0$"], lacks: &[] },
        // (Its root sign is of a font that says nothing of its glyphs: told by
        // its outline.)
        Card { number: 7, marks: 14, pictures: None, has: &[r"\frac{1}{4 + \sqrt{(x -1)}}"], lacks: &["˲", "\u{FFFD}"] },
    ]);
}

/// A cube root and a vector drawn as lines.
#[test]
fn maths_gcse_past_papers_cie_november_2022_v1_qp() {
    check("papers/used/Maths_GCSE_Past-Papers_CIE__November_2022_(v1)_QP.pdf", &[
        Card { number: 4, marks: 12, pictures: None, has: &[r"\sqrt[3]{3375}"], lacks: &[] },
        Card { number: 8, marks: 10, pictures: None, has: &[r"\overrightarrow{PR} = \begin{pmatrix}-2 \\ 1\end{pmatrix}"], lacks: &[] },
    ]);
}

/// Greek letters drawn as outlines, pictures under their option letters.
#[test]
fn physics_18() {
    check("papers/used/physics '18.pdf", &[
        Card { number: 8, marks: 1, pictures: Some(1), has: &[r"temperature $\theta$ for"], lacks: &[] },
        Card { number: 29, marks: 1, pictures: Some(4), has: &[r"angle $\theta$ when"], lacks: &[] },
    ]);
}

/// A letter drawn as an outline.
#[test]
fn physics_21() {
    check("papers/used/physics '21.pdf", &[
        Card { number: 2, marks: 10, pictures: None, has: &[r"the angular speed $\omega$ of"], lacks: &[] },
    ]);
}

/// A letter drawn as an outline inside a fraction.
#[test]
fn physics_a_level_past_papers_aqa_june_2022_qp() {
    check("papers/used/Physics_A-level_Past-Papers_AQA__June_2022_QP.pdf", &[
        Card { number: 15, marks: 1, pictures: Some(1), has: &[r"- [MCQ:A] $\frac{\theta d}{2\pi}$", r"- [MCQ:C] $\frac{2\pi d}{\theta}$"], lacks: &[] },
    ]);
}

/// The tick asked for.
#[test]
fn biology_gcse_past_papers_aqa_june_2022_qp() {
    check("papers/used/Biology_GCSE_Past-Papers_AQA__June_2022_QP.pdf", &[
        Card { number: 8, marks: 8, pictures: None, has: &["Tick (✓) **two** boxes."], lacks: &[] },
    ]);
}

/// An empty box for a power.
#[test]
fn maths_gcse_past_papers_ocr_june_2024_qp() {
    check("papers/used/Maths_GCSE_Past-Papers_OCR__June_2024_QP.pdf", &[
        Card { number: 12, marks: 2, pictures: Some(0), has: &[r"$6^{3} \times 6^{4} = 6^{\square}$", r"$(2^{2})^{4} = 2^{\square}$"], lacks: &[] },
    ]);
}

/// The bar of a mean, and pictures as options.
#[test]
fn physics_a_level_past_papers_edexcel_june_2022_qp_paper_1_edexcel_physics_as_level() {
    check("papers/used/Physics_A-level_Past-Papers_Edexcel__June_2022_QP_-_Paper_1_Edexcel_Physics_AS-level.pdf", &[
        Card { number: 1, marks: 1, pictures: Some(4), has: &["\n- [MCQ:A] ![Diagram]"], lacks: &[r"\mathbf{A}"] },
        Card { number: 17, marks: 14, pictures: None, has: &[r"its mean value $\bar{t}$."], lacks: &[] },
    ]);
}

/// A cube root beside a fraction of powers.
#[test]
fn maths_a_level_papers_wjec_june_2023_qp_unit_1_wjec_maths_as_level() {
    check("papers/used/Maths_A-level_Papers_WJEC__June_2023_QP_-_Unit_1_WJEC_Maths_AS-level.pdf", &[
        Card { number: 5, marks: 4, pictures: Some(0), has: &[r"$\sqrt[3]{512a^{2}} - \frac{a^{\frac{7}{6}} \times a^{-\frac{1}{3}}}{a^{\frac{1}{6}}}$"], lacks: &[] },
    ]);
}

/// The paragraph numbers of an article.
#[test]
fn physics_a_level_past_papers_wjec_wales_june_2022_qp_unit_3_wjec_physics_a_level() {
    check("papers/used/Physics_A-level_Past-Papers_WJEC-Wales__June_2022_QP_-_Unit_3_WJEC_Physics_A-Level.pdf", &[
        Card { number: 6, marks: 20, pictures: None, has: &["\nParagraph 1\n", "\nParagraph 9\n"], lacks: &[] },
    ]);
}

/// A power before a root, and equations joined by a brace.
#[test]
fn maths_a_level_papers_edexcel_june_2024_qp() {
    check("papers/used/Maths_A-level_Papers_Edexcel__June_2024_QP.pdf", &[
        Card { number: 13, marks: 8, pictures: None, has: &[r"x^{\frac{1}{2}} \sqrt{a - x}"], lacks: &[] },
        Card { number: 15, marks: 6, pictures: Some(0), has: &[r"\left.\begin{matrix}3x + 2y = 14 \\ 2x - 5y = 2\end{matrix}\right\} \Rightarrow"], lacks: &["⎫"] },
    ]);
}

/// Molecules drawn atom by atom, and the mass number before an element.
#[test]
fn chemistry_a_level_past_papers_ocr_a_june_2017_qp() {
    check("papers/used/Chemistry_A-level_Past-Papers_OCR-A__June_2017_QP.pdf", &[
        Card { number: 4, marks: 1, pictures: Some(4), has: &["\n- [MCQ:A] ![Diagram]"], lacks: &[] },
        Card { number: 6, marks: 1, pictures: Some(1), has: &[], lacks: &["below.\n4\n"] },
        Card { number: 7, marks: 1, pictures: Some(4), has: &["\n- [MCQ:D] ![Diagram]"], lacks: &[] },
        Card { number: 11, marks: 1, pictures: Some(1), has: &[r"analysed by ${}^{1}\mathrm{H}$ NMR"], lacks: &[] },
    ]);
}

/// Pictures as options.
#[test]
fn edexcel_21_edexcel() {
    check("papers/used/edexcel '21 edexcel.pdf", &[
        Card { number: 9, marks: 1, pictures: Some(5), has: &["\n- [MCQ:B] ![Diagram]"], lacks: &[r"\mathbf{B}"] },
    ]);
}

/// Variables in italics.
#[test]
fn maths_a_level_papers_aqa_further_june_2019_qp() {
    check("papers/used/Maths_A-level_Papers_AQA-Further__June_2019_QP.pdf", &[
        Card { number: 1, marks: 1, pictures: Some(0), has: &[r"$\{x : |x| < 1\}$"], lacks: &[] },
        Card { number: 6, marks: 8, pictures: Some(0), has: &["where $m$ and $n$ are integers."], lacks: &[] },
    ]);
}

/// The stimulus with its line numbers.
#[test]
fn economics_a_level_past_papers_ocr_june_2024_qp_paper_1_ocr_economics_a_level() {
    check("papers/used/Economics_A-level_Past-Papers_OCR__June_2024_QP_-_Paper_1_OCR_Economics_A-level.pdf", &[
        Card { number: 1, marks: 30, pictures: None, has: &["\n5 │ Partly due to competitive supply"], lacks: &[] },
    ]);
}

/// A letter drawn as an outline over a fraction bar.
#[test]
fn physics_22() {
    check("papers/unused/physics '22.pdf", &[
        Card { number: 19, marks: 1, pictures: Some(0), has: &[r"relative permittivity $\frac{\varepsilon}{3}$."], lacks: &[] },
    ]);
}

/// Graphs in two rows, each with its letter under it.
#[test]
fn edexcel_20_edexcel() {
    check("papers/unused/edexcel '20 edexcel.pdf", &[
        Card { number: 9, marks: 1, pictures: Some(5), has: &["\n- [MCQ:A] ![Diagram]", "\n- [MCQ:D] ![Diagram]"], lacks: &[] },
    ]);
}

/// Shapes drawn on squared paper.
#[test]
fn maths_gcse_past_papers_edexcel_a_old_june_2016_qp_paper_1_f_edexcel_a_maths_gcse() {
    check("papers/used/Maths_GCSE_Past-Papers_Edexcel-A-Old__June_2016_QP_-_Paper_1_(F)_Edexcel_(A)_Maths_GCSE.pdf", &[
        Card { number: 3, marks: 2, pictures: Some(1), has: &["\n\nTwo of the shapes are congruent."], lacks: &[] },
    ]);
}

/// Drawings with their letters down the side.
#[test]
fn physics_a_level_past_papers_ocr_b_june_2018_qp_paper_1_ocr_b_physics_as_level() {
    check("papers/used/Physics_A-level_Past-Papers_OCR-B__June_2018_QP_-_Paper_1_OCR_(B)_Physics_AS-level.pdf", &[
        Card { number: 5, marks: 1, pictures: Some(1), has: &[], lacks: &["\nD\n"] },
    ]);
}

/// A small drawing beside a large one, and the star before a question number.
#[test]
fn edexcel_17_edexcel() {
    check("papers/used/edexcel '17 edexcel.pdf", &[
        Card { number: 15, marks: 6, pictures: Some(2), has: &["The diagram shows apparatus"], lacks: &["*15", "* The diagram", "light detector\n"] },
    ]);
}

/// Powers with an italic letter between them.
#[test]
fn maths_gcse_past_papers_aqa_november_2017_qp() {
    check("papers/used/Maths_GCSE_Past-Papers_AQA__November_2017_QP.pdf", &[
        Card { number: 15, marks: 1, pictures: Some(0), has: &[r"$2xy^{2} \qquad 2xy \qquad 12x^{3}y^{2} \qquad 24x^{4}y^{3}$"], lacks: &[] },
    ]);
}

// ── The second round's papers (audited in run-audit2a) ──────────────────────

/// Extracts printed on the opposite page: speakers, dashes, a title in bold
/// italics.
#[test]
fn englishlit_gcse_wjec_wales_unit_2ah_jun2023() {
    check("papers/used/EnglishLit_GCSE_WJEC-Wales_Unit-2AH_Jun2023.pdf", &[
        Card { number: 11, marks: 10, pictures: Some(0), has: &["***An Inspector Calls***", "mother had been against it, and so had the assistant"], lacks: &[] },
        Card { number: 20, marks: 10, pictures: Some(0), has: &["–Keva – Keva – Keva – Keva –", "–Come on! I yelled"], lacks: &["$-"] },
        Card { number: 21, marks: 20, pictures: Some(0), has: &[], lacks: &["Keva – Keva"] },
        Card { number: 34, marks: 20, pictures: Some(0), has: &["***Resistance***"], lacks: &[] },
    ]);
}

/// A choice of parts with its extract printed after all the questions.
#[test]
fn history_gcse_edexcel_igcse_spec_4hi1_paper_1_jun2025() {
    check("papers/used/History_GCSE_Edexcel-IGCSE_Spec-4HI1-Paper-1_Jun2025.pdf", &[
        Card { number: 1, marks: 30, pictures: Some(0), has: &["**The French Revolution, c1780–99**", "Study Extract A.\n", "the inequality it represented"], lacks: &["Extract B"] },
        Card { number: 8, marks: 30, pictures: Some(0), has: &["Study Extract H.\n", "(c)(ii)"], lacks: &["Extract G"] },
    ]);
}

/// The key to a transcript is a table, and its pauses are no parts or marks.
#[test]
fn englishlang_al_eduqas_as_component_1_oct2020() {
    check("papers/used/EnglishLang_AL_Eduqas_AS-Component-1_Oct2020.pdf", &[
        Card { number: 1, marks: 50, pictures: Some(0), has: &["| (.) | micropause |", "| **rolling** | emphatic stress |"], lacks: &["\n\n(.) "] },
        Card { number: 2, marks: 50, pictures: Some(0), has: &[], lacks: &[] },
    ]);
}

/// Bars with their values over them are a chart, and so is the key in one line
/// under it.
#[test]
fn economics_al_edexcel_a_paper_2_jun2023() {
    check("papers/used/Economics_AL_Edexcel-A_Paper-2_Jun2023.pdf", &[
        Card { number: 2, marks: 5, pictures: Some(1), has: &["UK unemployment rate (%)"], lacks: &["4.6 4.4", "Dec 20"] },
        Card { number: 6, marks: 50, pictures: Some(1), has: &[" 5 │ the going rate."], lacks: &["Intra: within a region"] },
    ]);
}

/// Drawings in pieces, signs out of a font of pictures, and drawings to choose
/// from with their letters.
#[test]
fn physics_gcse_edexcel_igcse_new_spec_paper_2_jun2020() {
    check("papers/used/Physics_GCSE_Edexcel-IGCSE_New-Spec-Paper-2_Jun2020.pdf", &[
        Card { number: 1, marks: 13, pictures: Some(1), has: &["Draw the arrangement of particles in liquid nitrogen."], lacks: &["solid  liquid"] },
        Card { number: 5, marks: 6, pictures: Some(2), has: &[], lacks: &["\u{FFFD}"] },
        Card { number: 7, marks: 10, pictures: Some(3), has: &["Diagram 1"], lacks: &["force || magnetic field", "A  B"] },
    ]);
}

/// What the task is stands before it, and the space to write in is no text.
#[test]
fn spanish_al_cie_june_2024_31_jun2024() {
    check("papers/used/Spanish_AL_CIE_june-2024-31_jun2024.pdf", &[
        Card { number: 1, marks: 16, pictures: Some(0), has: &["Escribe **en español** entre 100 y 150 palabras"], lacks: &["Escribe el número de la tarea"] },
        Card { number: 2, marks: 24, pictures: Some(0), has: &["una redacción de 200 a 250 palabras"], lacks: &["\nO"] },
        Card { number: 3, marks: 24, pictures: Some(0), has: &["una redacción de 200 a 250 palabras"], lacks: &["Escribe el número de la tarea"] },
    ]);
}

/// The letters a question asks about, each before its answer line.
#[test]
fn biology_al_wjec_england_as_component_1_oct2020() {
    check("papers/used/Biology_AL_WJEC-England_AS-Component-1_Oct2020.pdf", &[
        Card { number: 5, marks: 13, pictures: Some(2), has: &["shown by:\n\n**[1 mark]**\n\nP\nQ\nR\n"], lacks: &[] },
    ]);
}

/// Signs with their names, and people's pictures beside what they say.
#[test]
fn french_gcse_cie_june_2024_21_jun2024() {
    check("papers/used/French_GCSE_CIE_june-2024-21_jun2024.pdf", &[
        Card { number: 2, marks: 5, pictures: Some(1), has: &["**Au supermarché**"], lacks: &["Librairie"] },
        Card { number: 5, marks: 5, pictures: Some(5), has: &["**Gérard**", "Je pars avec ma femme.", "On a l’intention de préparer les repas à tour de rôle."], lacks: &[] },
    ]);
}

/// Molecules drawn as one path, a catalyst over its arrow, a label of three
/// lines beside its drawing.
#[test]
fn chemistry_al_edexcel_paper_3_jun2025() {
    check("papers/used/Chemistry_AL_Edexcel_Paper-3_Jun2025.pdf", &[
        Card { number: 2, marks: 14, pictures: Some(4), has: &[], lacks: &[] },
        Card { number: 4, marks: 17, pictures: None, has: &[r"\xrightarrow{\mathrm{H}^{+}} \text{CH}_3"], lacks: &[] },
        Card { number: 7, marks: 14, pictures: Some(1), has: &["in the equipment shown."], lacks: &[r"$\text{dm}^{-3}$ acidified"] },
    ]);
}

/// A font whose names for its signs were guessed: the page is shown.
#[test]
fn furthermaths_al_cie_further_caie_further_paper_2_jun2025() {
    check("papers/used/FurtherMaths_AL_CIE-Further_CAIE-Further-Paper-2_Jun2025.pdf", &[
        Card { number: 1, marks: 5, pictures: Some(1), has: &[], lacks: &["\u{FFFD}", "$"] },
        Card { number: 3, marks: 6, pictures: Some(1), has: &[], lacks: &["\u{FFFD}", "$"] },
    ]);
}

/// Letters side by side are a product, in the formula they stand in.
#[test]
fn physics_al_wjec_wales_unit_5_jun2022() {
    check("papers/used/Physics_AL_WJEC-Wales_Unit-5_Jun2022.pdf", &[
        Card { number: 2, marks: 20, pictures: None, has: &[r"= BIl \sin\theta$", "$y$-axis", r"| Current, $I$ $/ \pm 0.1$ A | Mass, $m$ / g ||| Force, $F$ / mN | Uncertainty in force / mN |", "|  | Reading 1 | Reading 2 | Mean |  |  |"], lacks: &["*BIl*"] },
    ]);
}

/// A reaction in words, sketches whose axes have only a title, and bar charts
/// with their keys.
#[test]
fn biology_al_caie_paper_5_jun2021() {
    check("papers/used/Biology_AL_CAIE_Paper-5_Jun2021.pdf", &[
        Card { number: 1, marks: 21, pictures: Some(5), has: &["Fig. 1.1", "Fig. 1.3", "should be used to treat acid reflux rather than"], lacks: &["\npercentage concentration of ONPG", "ONP  +"] },
        Card { number: 2, marks: 9, pictures: None, has: &["| degrees of freedom | probability (p) ||||", "|  | 0.10 | 0.05 | 0.01 | 0.001 |"], lacks: &[] },
    ]);
}

/// Names of what is not in the insert, and quotes from a second font.
#[test]
fn englishlang_gcse_cie_paper_1_nov2021() {
    check("papers/used/EnglishLang_GCSE_CIE_Paper-1_Nov2021.pdf", &[
        Card { number: 1, marks: 30, pictures: Some(0), has: &["***Two lives***", "(‘As the rain … begin again.’)"], lacks: &["\u{FFFD}"] },
        Card { number: 2, marks: 25, pictures: Some(0), has: &["***The long hot walk***", r"\underline{\text{parched}}", "the thought of cucumber peel", "(i) parched"], lacks: &["\u{FFFD}", "overline"] },
    ]);
}

/// What a section asks of every answer: the texts to write about, how many
/// words, what the marks are for.
#[test]
fn englishlit_al_aqa_b_paper_1a_jun2021() {
    check("papers/used/EnglishLit_AL_AQA-B_Paper-1A_Jun2021.pdf", &[
        Card { number: 7, marks: 25, pictures: Some(0), has: &["In this section you must write about **two** texts.", "**One** text must be written pre-1900.", "*Tess of the D’Urbervilles* (pre-1900)"], lacks: &[] },
        Card { number: 8, marks: 25, pictures: Some(0), has: &["**One** text must be a drama text.", "*Death of a Salesman* (drama)"], lacks: &[] },
        Card { number: 2, marks: 25, pictures: Some(0), has: &["\u{2003}*Third trumpet*", "**ALBANY**\n\u{2003}Ask him his purposes, why he appears\n", "\n\u{2003}To the descent and dust below thy foot,\n", "\n**EDMUND** In wisdom I should ask thy name;\n\u{2003}But since"], lacks: &[] },
    ]);
}

#[test]
fn englishlang_gcse_cie_p2_2022() {
    check("papers/used/EnglishLang_GCSE_CIE_P2_2022.pdf", &[
        Card { number: 2, marks: 40, pictures: Some(0), has: &["Write about 350 to 450 words on **one** of the following questions.", "Up to 16 marks are available for the content", "**Descriptive Writing**"], lacks: &[] },
        Card { number: 5, marks: 40, pictures: Some(0), has: &["Write about 350 to 450 words", "**Narrative Writing**"], lacks: &["Descriptive"] },
    ]);
}

#[test]
fn economics_gcse_cie_9_1_paper_2_jun2025() {
    check("papers/used/Economics_GCSE_CIE-9-1_Paper-2_Jun2025.pdf", &[
        Card { number: 1, marks: 30, pictures: None, has: &["Refer to the source material in your answers."], lacks: &[] },
    ]);
}

/// An enquiry's title over its question, and each source's heading in bold.
#[test]
fn history_gcse_cie_9_1_paper_2_nov2023() {
    check("papers/used/History_GCSE_CIE-9-1_Paper-2_Nov2023.pdf", &[
        Card { number: 3, marks: 8, pictures: None, has: &["DID THE SECOND MOROCCAN CRISIS COME CLOSE TO CAUSING A WAR", "\n**SOURCE A**\n"], lacks: &[] },
    ]);
}

/// Energy levels are a drawing.
#[test]
fn physics_al_edexcel_p1_jun2024() {
    check("papers/used/edexcel_24_edexcel.pdf", &[
        Card { number: 18, marks: 15, pictures: Some(1), has: &["some energy levels of a hydrogen atom"], lacks: &["-0.54", "Not to scale"] },
    ]);
}

/// A diagram of classes goes whole, its boxes' lines in it.
#[test]
fn computerscience_al_eduqas_c2_jun2018() {
    check("papers/used/Computer-Science_A-level_Past-Papers_Eduqas__June_2018_QP_-_Component_2_Eduqas_Computer_Science_A-level.pdf", &[
        Card { number: 1, marks: 14, pictures: None, has: &["The class diagram represents"], lacks: &["#accountNumber", "+setAmount(Integer)"] },
    ]);
}

/// A note's star, and a speech that ends a line another began.
#[test]
fn englishlit_gcse_wjec_england_c1_jun2022() {
    check("papers/used/EnglishLit_GCSE_WJEC-England_C1_Jun2022.pdf", &[
        Card { number: 1, marks: 40, pictures: Some(0), has: &["\\**Romeo and Juliet* is a play about conflict.", "\n\\*5 of this question’s marks"], lacks: &[] },
        Card { number: 3, marks: 40, pictures: Some(0), has: &["but yet\n\u{2003}\u{2003}", "confused:\n\u{2003}\u{2003}Knavery’s plain face"], lacks: &[] },
        // A prose scene: what opens a paragraph within a speech stands under it.
        Card { number: 4, marks: 40, pictures: Some(0), has: &["\nBenedick\u{2003}\u{2003}*[He steps out.]* This can be no trick.", "\n\u{2003}\u{2003}I hear how I am censured."], lacks: &[] },
    ]);
}

/// Labels of an answer's lines, each set off from its line, and the parts as
/// the paper numbers them.
#[test]
fn biology_gcse_aqa_jun2019() {
    check("papers/used/Biology_GCSE_Past-Papers_AQA__June_2019_QP.pdf", &[
        Card { number: 6, marks: 13, pictures: None, has: &[], lacks: &["\nReason\n", "\nSubstance\n"] },
        Card { number: 7, marks: 14, pictures: None, has: &["\n**07.1** ", "\n**07.5** ", "Use your answer from Question **07.4**."], lacks: &["(d)"] },
    ]);
}

#[test]
fn computerscience_gcse_ocr_p2_2023() {
    check("papers/used/ComputerScience_GCSE_OCR_P2_2023.pdf", &[
        Card { number: 2, marks: 6, pictures: None, has: &["scores.length – 1"], lacks: &["Error 1 line number"] },
    ]);
}

/// What two questions are to be answered about is on the card of each, with a
/// box to tick beside every product.
#[test]
fn designtechnology_gcse_ocr_p1_2023() {
    check("papers/used/DesignTechnology_GCSE_OCR_P1_2023.pdf", &[
        Card { number: 6, marks: 12, pictures: None, has: &["\n☐ **Product 4**: Cube seat – (polymers)\n☐ **Product 5**: Watering can", "You should use the **same** product you chose for Question 5"], lacks: &["NEA"] },
    ]);
}

/// A program to complete keeps the lines that are all dots.
#[test]
fn computerscience_al_ocr_p1_2022() {
    check("papers/used/ComputerScience_AL_OCR_P1_2022.pdf", &[
        Card { number: 5, marks: 30, pictures: None, has: &["// if so, increment counter\n              ……", "if asc(c) >= 65 ……", "    next x\n    ……"], lacks: &["Difference 1"] },
    ]);
}

/// "This experiment" stands with the experiment it is.
#[test]
fn psychology_al_aqa_p1_jun2023() {
    check("papers/used/Psychology_A-level_Past-Papers_AQA__June_2023_QP_-_Paper_1_AQA_Psychology_A-level.pdf", &[
        Card { number: 5, marks: 2, pictures: None, has: &["Two groups of participants took part in a memory experiment."], lacks: &[] },
        Card { number: 6, marks: 4, pictures: None, has: &["Two groups of participants took part in a memory experiment."], lacks: &[] },
    ]);
}

/// Which questions to choose is not asked by any of them; how long each answer
/// should be is.
#[test]
fn german_al_edexcel_p2_2020() {
    check("papers/used/German_AL_Edexcel_9GN002que20201013_2020.pdf", &[
        Card { number: 12, marks: 50, pictures: Some(0), has: &["**Write between 300-350 words in German in response to each question**."], lacks: &["Respond to TWO", "section B"] },
    ]);
}

/// The underlined words of a transcript, and the number of its note.
#[test]
fn englishlang_al_eduqas_c1_2022() {
    check("papers/used/EnglishLang_AL_Eduqas_C1_2022.pdf", &[
        Card { number: 1, marks: 60, pictures: None, has: &[r"\underline{\text{yeah I did as a matter of fact}}", r"\underline{\text{but one of the things about}}", r"${}^{1}\text{beguilingly}$"], lacks: &[] },
    ]);
}

/// The arrow in a table's heading.
#[test]
fn science_gcse_cie_9_1_paper_3_nov2023() {
    check("papers/used/Science_GCSE_CIE-9-1_Paper-3_Nov2023.pdf", &[
        Card { number: 9, marks: 11, pictures: None, has: &[r"\leftarrow"], lacks: &[] },
    ]);
}

/// Two classes joined by a line are one picture, and a sentence that ends in a
/// name in code runs on to it.
#[test]
fn computerscience_al_cie_p4_nov2020() {
    check("papers/used/ComputerScience_AL_CIE_P4_Nov2020.pdf", &[
        Card { number: 3, marks: 16, pictures: Some(1), has: &["The function `Substring(Variable, StartingCharacter, NumberOfCharacters)` can be used", "in the first element in `QuizBank`."], lacks: &["QuizQs : ARRAY", "\nProgram code\n"] },
    ]);
}

/// A choice of two tasks carries the marks of one.
#[test]
fn spanish_gcse_cie_june_2024_41() {
    check("papers/used/Spanish_GCSE_CIE_june-2024-41_jun2024.pdf", &[
        Card { number: 3, marks: 28, pictures: Some(0), has: &["(a) **Un año en el extranjero**", "\nO\n", "(b) **La salud**"], lacks: &[] },
    ]);
}

/// The texts of a section stand with each of its questions, up to where they
/// end, whatever is in brackets in them.
#[test]
fn englishlang_al_wjec_unit_4_jun2024() {
    check("papers/used/EnglishLang_AL_WJEC_Unit-4_Jun2024.pdf", &[
        Card { number: 2, marks: 40, pictures: None, has: &["KEY TO TRANSCRIPTIONS", "**Text A An extract from a television cookery programme**", "(.) **baklava** with an orange infused syrup", "mix it in like this?"], lacks: &[] },
    ]);
}

/// The figures of a booklet stand beside the part that sends to them (the
/// second page of this one whole: a photograph and a table).
#[test]
fn geography_al_edexcel_as_paper_1_jun2022() {
    check("papers/used/Geography_A-level_Past-Papers_Edexcel__June_2022_QP_-_Paper_1_Edexcel_Geography_AS-level.pdf", &[
        Card { number: 1, marks: 28, pictures: Some(2), has: &["(b) Study Figure 1a in the Resource Booklet.\n\n![", ")\n\n(i) Calculate the area of Box A"], lacks: &["Named example"] },
    ]);
}
