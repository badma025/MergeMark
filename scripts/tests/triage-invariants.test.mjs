// node --test scripts/tests/triage-invariants.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { cardFormatFindings, cardTextFindings, checkPaper, displayFindings, taggedMarks } from "../lib/triage-invariants.mjs";

const codes = (content) => cardTextFindings(content).map((f) => f.code);

test("a currency sign that lost its $ is found", () => {
  // CIE GCSE Jun 2007 Q2, Edexcel GCSE Mar 2013 Q6, Edexcel IGCSE Jan Q6
  for (const text of ["Marguerite earns \\336 per month.", "between pounds (£) and dollars (\\).", "Dilip buys a painting for \\ 675"]) {
    assert.deepEqual(codes(text), ["lost-currency"], text);
  }
  for (const text of ["It costs \\$3 to run.", "$\\begin{pmatrix}1 \\\\ 2\\end{pmatrix}$", "Line one\\\\ 2 more", "$a \\ 2$"]) {
    assert.deepEqual(codes(text), [], text);
  }
});

test("page furniture left in a card is found", () => {
  for (const line of ["N10605A 3 Turn over", "Turn $\\mathbf{o}\\mathbf{v}\\mathbf{e}\\mathbf{r}_U$", "TURN OVER FOR QUESTION 22(c)", "Turn over for Section B", "Question 19 continued.", "(1420U50-1A) Turn over.", "© WJEC CBAC Ltd.", "DO NOT WRITE IN THIS AREA", "P 58360 AOI 228"]) {
    assert.deepEqual(codes(`Find x.\n${line}\n(b) Find y.`), ["page-furniture"], line);
  }
  // What the question prints for itself is not furniture
  for (const line of ["Turn over for $\\mathbf{a}$ spare diagram if you need to redraw your Venn diagram.", "She turns over the top card.", "(Source: © Peter Voronov/Shutterstock)", "Do not write about active sites in your answer.", "till his brains turn o’ th’ toe like a parish-top."]) {
    assert.deepEqual(codes(`Find x.\n${line}`), [], line);
  }
});

test("the app shows what a card's text says", () => {
  // Citizenship Q36, French 3H Q6, CIE CS Q4, OCR B Biology Q3, Eduqas maths Q10
  for (const text of [
    "Which four countries are members of the Commonwealth?\nA Australia\nB China\nC France\nD Germany\nE India\nF Jamaica\n\n**[4 marks]**",
    "(a) Which is a gas?\n- [MCQ:A] iron\n- [MCQ:B] neon\n- [MCQ:C] gold\n- [MCQ:D] lead\nYour answer\n**[1 mark]**",
    "The ........................ system is run on the firmware.\n**[1 mark]**",
    "Mean $=$........................ lumps\n**[1 mark]**",
    "| $x$ | $-2$ | $-1$ | 0 |\n|---|---|---|---|\n| $y$ |  |  | 900 000 |",
    "Use `print` to show the `total`.",
  ]) {
    assert.deepEqual(displayFindings(text), [], text);
  }
  // What the display code did before each of these was found
  const shows = (text, shown) => displayFindings(text, shown).map((f) => f.code);
  const list = "Which is it?\nA one\nB two\nC three\nD four\nE five\nF six";
  assert.deepEqual(shows(list, "Which is it?\n\n- [MCQ:A] one\n- [MCQ:B] two\n- [MCQ:C] three\n- [MCQ:D] four\n- [MCQ:E] five\nF six"), ["option-box"]);
  assert.deepEqual(shows("Which?\n- [MCQ:D] lead\nYour answer", "Which?\n\n- [MCQ:D] lead\nYour answer"), ["option-box"]);
  assert.deepEqual(shows("Which?\n- [MCQ:D] lead\n**[1 mark]**", "Which?\n\n- [MCQ:D] lead **[1 mark]**"), ["option-box"]);
  assert.deepEqual(shows("(a) Which?\n(b) Why?", "Which?\n(b) Why?"), ["part-label-dropped"]);
  assert.deepEqual(shows("**07.1** Which?\n**07.2** Why?", "Which?\n**07.2** Why?"), ["part-label-dropped"]);
  assert.deepEqual(shows("The .............. system is run", "The system is run"), ["gap-hidden"]);
  assert.deepEqual(shows("The gas in the jar is called ............ .", "The gas in the jar is called."), ["gap-hidden"]);
  assert.deepEqual(shows("(e) Tienen varios colores. ............", "(e) Tienen varios colores."), []);
  // A gap in a formula has a form of its own on the card (Chemistry OCR A Nov 2020 Q8)
  const equation = ".........Cu $+ .........\\text{HNO}_3 \\rightarrow .........\\text{NO}_2$";
  assert.deepEqual(shows(equation, "............ Cu $+ \\text{............}\\text{HNO}_3 \\rightarrow \\text{............}\\text{NO}_2$"), []);
  assert.deepEqual(shows(equation, "Cu $+ \\text{HNO}_3 \\rightarrow \\text{NO}_2$"), ["gap-hidden"]);
  assert.deepEqual(shows("How long does it take?\n............ hours ............ minutes", "How long does it take?"), []);
  assert.deepEqual(shows("6 $\\text{dm}^{3}$", "6 \\text{dm}$^{3}$"), ["latex-shown"]);
  assert.deepEqual(shows("| a | $-2$ | $-1$ |", "| a | ^{-2}$$ | $-1$ |"), ["table-row-changed"]);
});

test("faults in how a card is set are found", () => {
  const found = (content) => cardFormatFindings(content).map((f) => f.code);
  // Each as a card once had it (docs/CARD_FORMAT_1_0_PLAN.md)
  const faults = {
    "lost-tick": "Tick ( ) **one** box.\nIt is hot.",
    "bracket-piece": "Find the matrix\n⎛ 2 ⎞",
    "empty-root": "Work out $\\sqrt[3]{} + 2$",
    "loose-script": "Write down the nucleon number of ${}^{-}$ 27.",
    "words-subtracted": "The $\\text{enzyme}-\\text{substrate}$ complex forms.",
    "ends-in-choice": "Explain one cause of the war.\n\n**[12 marks]**\nEITHER",
    "starts-mid-sentence": "of the solution was found by titration.",
    "lone-bullet": "You must\n•\nanswer in French.",
    "answer-label": "- [MCQ:D] lead\nYour answer\n**[1 mark]**",
    "part-number": "Name the part.\n0 3 . 2 Give one reason.",
    "hyphen-minus": "Carrots hold $\\beta-\\text{carotene}$.",
    "emphasis-open": "Write **two reasons.\nExplain each.",
    "equal-options": "Which?\n- [MCQ:A] rises\n- [MCQ:B] rises\n- [MCQ:C] falls",
    "missing-option": "Which?\n- [MCQ:A] rises\n- [MCQ:C] falls\n- [MCQ:D] stays",
    "repeated-picture": "Look.\n![Diagram](a.png)\nLook again.\n![Diagram](a.png)",
    "nothing-to-complete": "Complete the sentence.\nThe gas is called .",
    "number-in-sentence": "He walked along the river until he came to the\n15\nold bridge and stopped.",
    "prose-table": `| | The company was founded in ${"1998 and grew ".repeat(6)} |\n| --- | --- |\n| | It sells bread. |`,
    "odd-sign": "The standard enthalpy change ΔHө is measured at 25 ◦C.",
    "dollar-in-maths": "The rate is $£0.80 = \\$1$ today.",
    "digits-together": "One hectare is $10 000\\mathrm{m}^{2}$.",
    "loose-atoms": "Draw the structure.\nH H\nC C\nName it.",
    "empty-gap": "The heart pumps blood through the . It has four chambers.",
    "lone-sign": "The angle is 30\n°\nto the line.",
    "notice": "Name it.\nEND OF QUESTIONS",
    "first-part": "Look at the table.\n(b) Why?\n(c) How?",
    "raised-point": "Given that $S_{xx} = 11503\\cdot91304$, find $r$.",
    "heading-row": "|  |  |\n| --- | --- |\n| Time | Distance |\n| 1 | 20 |\n| 2 | 35 |",
    "no-arrow": "Balance it.\n$2\\mathrm{H}_{2} + \\mathrm{O}_{2}\\quad 2\\mathrm{H}^{+} + \\mathrm{OH}^{-}$",
    "nothing-to-draw-on": "Draw the graph of $y = 2x$ on the grid.",
    "lone-letter": "The bridge is shown here.\nP\nWork out the height of the bridge.",
    "tag-in-code": "Look at this program.\n```\nx = 1\nprint(x)\n**[2 marks]**\n```",
    "options-in-rows": "Which is right?\n23 - 19  13 - 9  21 - 18\nA  B  C",
    "loose-scale": "The graph shows the height of a plant.\n30\n20\n10\nDescribe it.",
    "gap-in-sentence": "On very hot days, the parents of Olga get\u2003\u2003and stay at home.",
    "star-as-bullet": "* (b) Interactions make the beam visible.",
    "answers-without-boxes": "What is our galaxy?\nTick (✓) **one** box.\nBlack Eye\nHockey Stick\nMilky Way\nSculptor Dwarf",
    "tight-after-marks": "(a) Name it.\n\n**[1 mark]**\nThe table shows the results.",
    "credits": "Compare the texts.\n\n**Picture credits**\nText A: www.example.org",
    "other-label": "(a) Name the gas.\n(b) Use your answer to Question 07.1 to work out the mass.",
    "broken-address": "Source: https://www.example.org/ news/2019/story.html",
    "caption-between": "Look at the figures.\n![Diagram](a.png)\n\n**Figure 1**\n\n![Diagram](b.png)",
    "open-formula": "Complete the equation.\n$+ \\qquad \\rightarrow$",
    "loose-scripts": "Balance the equation.\n$\\mathrm{H}+\\mathrm{O}$\n2 2\nName the gas.",
    "split-by-picture": "Vikram wanted to know how many moths there were in a small\n![Diagram](a.png)\nwoodland near his home.",
    "drawing-not-shown": "The probability scale below shows four events. Which is likely?",
    "broken-line": `The volume of the paperweight was measured by lowering it into water and reading the\nscale on the cylinder.`,
  };
  assert.ok(found("*15 The diagram shows a filter.").includes("part-number"));
  // Parts with the numbers AQA prints
  assert.ok(found("Look at the table.\n**07.2** Why?\n**07.3** How?").includes("first-part"));
  assert.ok(found("**02.1** Complete the sentence.\nThe gas is called .\n**02.2** Name it: ______").includes("nothing-to-complete"));
  assert.ok(!found("Complete these sentences.\n**02.1** The gas is called ______ .\n**02.2** Use your answer to Question **02.1**.").length);
  assert.ok(found("(a) What is the resolution?\nTick (✓) **one** of the boxes.\n☐ A\n☐ B\n\n(b) How fast?\nTick (✓) **one** box.\n0.3 m/s\n3.0 m/s\n30 m/s").includes("answers-without-boxes"));
  assert.ok(found("Escribe un blog.\n**[24 marks]**\nO").includes("ends-in-choice"));
  assert.ok(found("Vikram counted the moths there were in a small\n![Diagram](a.png)\nwoodland.").includes("split-by-picture"));
  assert.ok(found("The pie chart shows the sales.\n![Diagram](a.png)\nThe bar chart below shows the costs.").includes("drawing-not-shown"));
  assert.ok(!found("The graph shows the sales.\n![Diagram](a.png)\nWhat does the graph below show? The graph shows a rise.").includes("drawing-not-shown"));
  assert.ok(found("Assess the extent.\n**Acknowledgments**\nPearson Education Ltd. gratefully acknowledges all following sources used:").includes("notice"));
  for (const text of [
    "Complete the error interval for $t$.\n\n**[2 marks]**",
    "Complete the molecular formula of the molecule.\nMolecular formula $= \\mathrm{C}$ H",
    "(i) Complete the order of hardness of the samples.\nD  C",
    "Complete the electronic configuration of the chloride ion.",
    "Complete the probability distribution table.\nProbability  0.64",
  ]) assert.ok(found(text).includes("nothing-to-complete"), text);
  for (const [code, text] of Object.entries(faults)) assert.ok(found(text).includes(code), `${code}: ${JSON.stringify(found(text))}`);
  // What a question prints for itself
  for (const text of [
    "Which is it?\n**[1 mark]**\n- [MCQ:A] iron\n- [MCQ:B] neon",
    "Write an essay.\n\n**[9 marks]**\n[+**3 SPaG marks**]\n\n(a) Use your answer to part (b).",
    "See https://www.example.org/news/2019. The story is short.",
    "**Figure 1**\n![Diagram](a.png)\n\n**Figure 2**\n\n![Diagram](b.png)",
    "Tick (✓) **one** box.\n☐ Black Eye\n☐ Hockey Stick\n☐ Milky Way",
    "\\*(a) Interactions make the beam visible.\n\\* la pression = pressure",
    "Tick (✓) **one** box.\n- [MCQ:A] iron\n- [MCQ:B] neon",
    "(i) (a) Explain why.\n(b) Show that it is divergent.\n(ii) Find $p$.",
    "Which pair?\n- [MCQ:A] ![Diagram](a.png)\n- [MCQ:B] ![Diagram](b.png)",
    "Complete the sentence.\nThe gas is called __________ .",
    "Complete the balanced half-equation.\n$\\rightarrow \\mathrm{O}_2 +$",
    "| x | 1 | 2 |\n| --- | --- | --- |\n| y |  | 5 |\n(a) Complete the table.",
    "Complete the table in the Printed Answer Booklet.",
    "Complete each statement by writing the missing power in the box.\n\n(a) $6^{3} \\times 6^{4} = 6^{\\square}$\n\n(b) $(2^{2})^{4} = 2^{\\square}$",
    "\\* Discuss the use of drones.",
    "$2\\mathrm{H}_{2} + \\mathrm{O}_{2} + \\mathrm{N}_{2} \\rightarrow 2\\mathrm{H}_{2}\\mathrm{O}$",
    "|  | Boys | Girls |\n| --- | --- | --- |\n| Walk | 3 | 4 |\n| Bus | 5 | 6 |",
    "Show that $2 \\cdot 3 \\cdot 5 = 30$.",
    "The program uses an array called `seats` to look up the number of the row.",
    "5 │ He walked along the river until he came to the old bridge and the\nmill beside it.",
    "© Nicholas Toh/Alamy Stock Photo\nDescribe the photograph.",
    "Work out $\\left(\\frac{1}{2}\\right)^{3}$ and $\\sqrt[3]{27}$.\n**Show your working.**",
    "from *A Toccata of Galuppi’s*\nI\nOh Galuppi, Baldassaro, this is very sad to find!",
    "It costs \\$12 or \\$15, and $x$ is $\\log_3 2x + 10\\,000$.\n◦ iron\n◦ neon",
    "```\nprint(total\n)\n```\nWhat does the program print?",
  ]) {
    assert.deepEqual(found(text), [], text);
  }
});

test("parts to choose from count once, as the import counts them", () => {
  // (The same cards as `sum_inline_marks` is tested with, in validate.rs.)
  const sums = [
    ["Elige **uno** de estos temas 3(a) **o** 3(b).\n(a) **Un año**\n**[28 marks]**\nO\n(b) **La salud**\n**[28 marks]**", 28],
    ["Answer **either** Question 1(a) **or** Question 1(b).\nEITHER\n(a) One.\n**[16 marks]**\nOR\n(b) Two.\n**[16 marks]**", 16],
    ["Use one of your answers to (a) and (b).\n(a) One.\n**[2 marks]**\n(b) Two.\n**[3 marks]**", 5],
    ["Select the language of your choice from section (a), (b) or (c).\n(a) One.\n**[8 marks]**\n(b) Two.\n**[8 marks]**\n(c) Three.\n**[8 marks]**", 8],
    ["(a) State one cause.\n**[2 marks]**\nOR\n(b) Explain.\n**[4 marks]**", 6],
    // The parts of an AQA paper by the numbers it prints: the choice ends at
    // the next of them.
    ["EITHER\n**02.1** One.\n**[9 marks]**\nOR\n**02.2** Two.\n**[9 marks]**\n**02.3** Three.\n**[4 marks]**", 13],
  ];
  for (const [card, sum] of sums) assert.equal(taggedMarks(card), sum, card);
});

test("a letter alone is a label, unless it is the Spanish for \"or\"", () => {
  const found = (content) => cardFormatFindings(content).map((f) => f.code);
  assert.ok(!found("(a) **Un año sabático**\n**[28 marks]**\nO\n(b) **La salud**").includes("lone-letter"));
  assert.ok(found("Name the gas.\n**[2 marks]**\nO\nThe tube is heated.").includes("lone-letter"));
  assert.ok(found("Name the gas.\n**[2 marks]**\nP\n(b) Heat the tube.").includes("lone-letter"));
});

test("what a paper prints for the candidate's own use is furniture", () => {
  const found = (content) => cardTextFindings(content).map((f) => f.code);
  for (const line of ["You may use this space to plan your answer.", "Space for calculations", "**[Gesamtpunktzahl: 8]**", "[PAUSE]", "The space below can be used to plan your work before starting on the next page."]) {
    assert.deepEqual(found(`Discuss.\n${line}`), ["page-furniture"], line);
  }
  assert.deepEqual(found("The space station can be used to plan experiments."), []);
});

test("checkPaper reports what is left in a card's text", () => {
  const cards = [{ question_number: 1, marks: 2, content: "Marguerite earns \\336 per month.\nN16611A 3 Turn over", needs_review: false }];
  const { findings } = checkPaper({ cards, sourcePdf: null, cardsDir: ".", cert: {} });
  for (const code of ["lost-currency", "page-furniture"]) {
    assert.ok(findings.some((f) => f.code === code && f.severity === "fail" && f.question === 1), JSON.stringify(findings));
  }
});

// AQA Economics Jun 2021 prints a total of 80: Context 1 (Q1-4) or Context 2
// (Q5-8), 40 marks each, and one of three 40-mark essays (Q9-10, Q11-12,
// Q13-14). Its cards carry every alternative: 200 marks.
const pdf = "papers/used/Economics_A-level_Past-Papers_AQA__June_2021_QP.pdf";
const marks = { 1: 2, 2: 4, 3: 9, 4: 25, 5: 2, 6: 4, 7: 9, 8: 25, 9: 15, 10: 25, 11: 15, 12: 25, 13: 15, 14: 25 };
const cards = Object.entries(marks).map(([q, m]) => ({ question_number: Number(q), marks: m, content: `Question ${q}. [${m} marks]`, needs_review: false }));
const choiceGroups = [[[1, 2, 3, 4], [5, 6, 7, 8]], [[9, 10], [11, 12], [13, 14]]];

test("a choose-one paper is compared with the questions a candidate answers", { skip: !existsSync(pdf) }, () => {
  const { stats, findings } = checkPaper({ cards, sourcePdf: pdf, cardsDir: ".", cert: { choiceGroups } });
  assert.equal(stats.marksSum, 200);
  assert.equal(stats.marksAnswered, 80);
  assert.equal(stats.marksTotal, "MATCH");
  assert.ok(!findings.some((f) => /marks-total/.test(f.code)), JSON.stringify(findings));
});

test("without its choices the same paper is over its printed total", { skip: !existsSync(pdf) }, () => {
  const { stats, findings } = checkPaper({ cards, sourcePdf: pdf, cardsDir: ".", cert: {} });
  assert.equal(stats.marksTotal, "MISMATCH");
  assert.ok(findings.some((f) => f.code === "marks-total-over"));
});

test("parts printed as EITHER … OR … count once against the card's marks", () => {
  // Edexcel A Economics Jun 2018 Q6: (a)-(e) and EITHER (f) OR (g), 60 marks.
  const content = "(a) Explain.\n**[4 marks]**\n(b) Assess.\n**[10 marks]**\n(c) Explain.\n**[5 marks]**\n(d) Explain.\n**[6 marks]**\n(e) Discuss.\n**[15 marks]**\nEITHER\n(f) Evaluate.\n**[20 marks]**\nOR\n(g) Evaluate.\n**[20 marks]**";
  // (However the words are set: "Either", "**Or**,".)
  for (const printed of [content, content.replace("EITHER", "**Either**").replace("OR\n", "Or,\n")]) {
    const { findings } = checkPaper({ cards: [{ question_number: 6, marks: 60, content: printed, needs_review: false }], sourcePdf: null, cardsDir: ".", cert: {} });
    assert.ok(!findings.some((f) => /marks-tag/.test(f.code)), JSON.stringify(findings));
  }
});

test("alternatives carrying different marks fail the paper", { skip: !existsSync(pdf) }, () => {
  const uneven = cards.map((c) => (c.question_number === 12 ? { ...c, marks: 20 } : c));
  const { findings } = checkPaper({ cards: uneven, sourcePdf: pdf, cardsDir: ".", cert: { choiceGroups } });
  assert.ok(findings.some((f) => f.code === "choice-alternatives-differ" && f.severity === "fail"), JSON.stringify(findings));
});

test("a part printed after the alternatives counts on its own", () => {
  const content = "EITHER\n(f) Evaluate.\n**[25 marks]**\nOR\n(g) Evaluate.\n**[20 marks]**\n(h) Explain.\n**[5 marks]**";
  const { findings } = checkPaper({ cards: [{ question_number: 6, marks: 30, content, needs_review: false }], sourcePdf: null, cardsDir: ".", cert: {} });
  assert.ok(!findings.some((f) => /marks-tag/.test(f.code)), JSON.stringify(findings));
});

// OCR A Chemistry Jun 2022 prints no choice instruction.
const noChoicePdf = "papers/used/Chemistry_A-level_Past-Papers_OCR-A__June_2022_QP.pdf";
test("alternatives the paper does not print are not counted", { skip: !existsSync(noChoicePdf) }, () => {
  const { stats, findings } = checkPaper({ cards, sourcePdf: noChoicePdf, cardsDir: ".", cert: { choiceGroups } });
  assert.equal(stats.marksAnswered, undefined);
  assert.ok(findings.some((f) => f.code === "choice-not-printed"), JSON.stringify(findings));
});
