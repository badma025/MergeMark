import assert from 'node:assert/strict';
import test from 'node:test';
import { displayMarkdown } from './display-markdown.ts';
import { GAP, MATHS_GAP, showAnswerGaps } from './answer-gaps.ts';

const dots = '.'.repeat(60);

test('a gap to fill in stays where it is printed, at one length', () => {
  // CIE IGCSE Computer Science 2023 Q4, Edexcel GCSE French 2023 Q5
  assert.equal(showAnswerGaps(`The ${dots} system is run on the firmware`), `The ${GAP} system is run on the firmware`);
  assert.equal(showAnswerGaps(`(a) ${dots} likes to help the homeless.`), `(a) ${GAP} likes to help the homeless.`);
  assert.equal(showAnswerGaps(`joined together is called a ${dots} .`), `joined together is called a ${GAP}`);
  assert.equal(showAnswerGaps(`${'. '.repeat(20)}medicines kill pathogens.`), `${GAP} medicines kill pathogens.`);
  assert.equal(showAnswerGaps('Play-safe strategy for Xander is ____________'), `Play-safe strategy for Xander is ${GAP}`);
});

test('gaps in a table, in a list of places and in maths stay', () => {
  assert.equal(showAnswerGaps(`| argon | ${dots} | 40 |`), `| argon | ${GAP} | 40 |`);
  assert.equal(showAnswerGaps(`1 ${dots} 2 ${dots}`), `1 ${GAP} 2 ${GAP}`);
  assert.equal(showAnswerGaps(`\${}^{${dots}}_{${dots}}Xe\\quad$`), '${}^{\\ldots}_{\\ldots}Xe\\quad$');
  assert.equal(showAnswerGaps(`${dots}Cu`), `${GAP} Cu`);
  assert.equal(showAnswerGaps(String.raw`Length $= \ldots\ldots\ldots........ \ldots\ldots$.. µm`), `Length $= ${MATHS_GAP}$ µm`);
});

test('a line of nothing but answer space is left off, with its unit', () => {
  for (const line of [dots, `${dots} cm`, `£${dots}`, `(${dots}, ${dots})`, `$${dots}\\ \\text{cm}^{2}$`, `${dots} cm, ${dots} cm`]) {
    assert.equal(showAnswerGaps(`Find it.\n${line}\nNext.`), 'Find it.\nNext.', line);
  }
  assert.equal(showAnswerGaps(`(b) ${dots}`), '(b)');
  assert.equal(showAnswerGaps(`${dots} **[2 marks]**`), '**[2 marks]**');
});

test('a gap that has a printed line to itself stays in its sentence', () => {
  assert.equal(showAnswerGaps(`which is stored in the\n${dots}\nof the cell.`), `which is stored in the\n${GAP}\nof the cell.`);
});

test("an answer box's label is not part of the question", () => {
  assert.equal(showAnswerGaps('- [MCQ:D] 2IF\nYour answer\n\n**[1 mark]**'), '- [MCQ:D] 2IF\n\n**[1 mark]**');
  assert.equal(showAnswerGaps('Justify your answer.\nYour answer should name both.'), 'Justify your answer.\nYour answer should name both.');
});

test('ellipses, code, and picture paths are left alone', () => {
  for (const s of ['La abuela de Carlos vive con …', 'and so on....', '`FOR i = 1 TO ............`', '```\nx = ............\n```', '![Diagram](C:/a_______b/c.png)']) {
    assert.equal(showAnswerGaps(s), s);
  }
  assert.equal(showAnswerGaps(showAnswerGaps(`The ${dots} plane`)), `The ${GAP} plane`);
});

test('a gap after maths keeps its space, and a grouped number keeps its line', () => {
  // OCR B Biology Jun 2023 Q3, Edexcel Business P2 2023 Q2
  assert.equal(displayMarkdown('Mean $=$........................ lumps'), `Mean $=$ ${GAP} lumps`);
  assert.equal(displayMarkdown('| Sales | 900 000 |\n|---|---|\n| Costs | 325 000 |').split('\n')[0], '| Sales | 900\u00a0000 |');
});

test('a sentence keeps its stop before the dots for its answer', () => {
  assert.equal(showAnswerGaps('(e) Tienen varios tamaños. ..................'), '(e) Tienen varios tamaños.');
  assert.equal(showAnswerGaps('(iv) State the value for this $\\chi^{2}$ test. . ............... **[1 mark]**'), '(iv) State the value for this $\\chi^{2}$ test. **[1 mark]**');
  assert.equal(showAnswerGaps('It is cold. ............ is the coat.'), `It is cold. ${GAP} is the coat.`);
  assert.equal(showAnswerGaps('The capital is ..................'), `The capital is ${GAP}`);
});

test('the gap after the number of a list entry stays', () => {
  const card = showAnswerGaps('Products: 1. .................... 2. ....................');
  assert.equal((card.match(/\.{12}/g) ?? []).length, 2);
});

test('an answer line keeps the number AQA prints beside it', () => {
  assert.equal(showAnswerGaps('**07.2** .................... **[1 mark]**'), '**07.2** **[1 mark]**');
  assert.equal(showAnswerGaps('**07.2** The gas is .................... **[1 mark]**'), `**07.2** The gas is ${GAP} **[1 mark]**`);
});
