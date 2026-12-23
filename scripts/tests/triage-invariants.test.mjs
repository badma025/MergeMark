// node --test scripts/tests/triage-invariants.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { cardTextFindings, checkPaper, displayFindings } from "../lib/triage-invariants.mjs";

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
  for (const line of ["N10605A 3 Turn over", "Turn $\\mathbf{o}\\mathbf{v}\\mathbf{e}\\mathbf{r}_U$", "TURN OVER FOR QUESTION 22(c)", "Turn over for Section B", "Question 19 continued.", "(1420U50-1A) Turn over.", "© WJEC CBAC Ltd.", "DO NOT WRITE IN THIS AREA"]) {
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
  assert.deepEqual(shows("The .............. system is run", "The system is run"), ["gap-hidden"]);
  assert.deepEqual(shows("6 $\\text{dm}^{3}$", "6 \\text{dm}$^{3}$"), ["latex-shown"]);
  assert.deepEqual(shows("| a | $-2$ | $-1$ |", "| a | ^{-2}$$ | $-1$ |"), ["table-row-changed"]);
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
  const { findings } = checkPaper({ cards: [{ question_number: 6, marks: 60, content, needs_review: false }], sourcePdf: null, cardsDir: ".", cert: {} });
  assert.ok(!findings.some((f) => /marks-tag/.test(f.code)), JSON.stringify(findings));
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
