import assert from 'node:assert/strict';
import test from 'node:test';
import { normalizeMCQOptions, formatMcqOptionBody } from './preprocess-mcq.ts';

test('preserves prose with inline math and normalizes repeated dollars', () => {
  for (const body of [String.raw`The mass of $^{235}_{92}\text{U}$ is greater than the products.`, String.raw`$\alpha$ emission.`, String.raw`1.38 $\times 10^{-7}$ V m$^{-1}$ upwards`, String.raw`the charge stored on a capacitor separated by $1\ \text{m}$`]) {
    assert.equal(formatMcqOptionBody(body), body);
  }
  assert.equal(formatMcqOptionBody('$$$x$$$ is larger'), '$x$ is larger');
  assert.equal(formatMcqOptionBody(String.raw`The quantity has a factor of \mu`), String.raw`The quantity has a factor of \mu`);
});

test('closes option math before the next option and promotes trailing stem images', () => {
  const result = normalizeMCQOptions('Stem\n- [MCQ:A] $x\n- [MCQ:B] $y$\n- [MCQ:C] no\n- [MCQ:D] yes\n\n![Graph](graph.png)');
  assert.ok(result.includes('- [MCQ:A] $x$\n- [MCQ:B] $y$'), result);
  assert.ok(result.indexOf('![Graph]') < result.indexOf('- [MCQ:A]'), result);
});

test('binds four trailing diagrams as distinct visual choices', () => {
  const result = normalizeMCQOptions('Which distribution gives zero field?\n\n' + [...'ABCD'].map(l => `![Diagram](image_${l}.png)`).join('\n\n'));
  for (const l of 'ABCD') assert.ok(result.includes(`- [MCQ:${l}] ![Option ${l}](image_${l}.png)`), result);
});

test('never invents a stacked fraction from flattened option rows', () => {
  // Text order alone ("A 3" then "R") cannot say whether this is R/3, 3R or
  // a value and a unit; the backend rebuilds real fractions from fraction-bar
  // geometry, so the frontend leaves such rows as printed.
  const raw = 'What is the radius?\nA 3\n\nR\nB 4\nR\nC 5\nR\nD 6\nR';
  const result = normalizeMCQOptions(raw);
  assert.ok(!result.includes('\\frac'), result);
  for (const [i, letter] of [...'ABCD'].entries()) assert.ok(result.includes(`[MCQ:${letter}] ${i + 3} R`), result);
  assert.equal(normalizeMCQOptions(result), result);
});

test('the parts printed after an option list stay outside its last option', () => {
  // Edexcel A Biology Jun 2021 Q5: part (iii) closes with options A-D, then
  // the card goes on with parts (iv) and (c).
  const raw = 'Which part of the cell is the location for this process?\n\n**[1 mark]**\nA cytoplasm\nB mitochondrion\nC nucleus\nD rough endoplasmic reticulum\n\n(iv) Describe the role of the tRNA.\n\n**[2 marks]**\n\n(c) Give two differences.';
  const result = normalizeMCQOptions(raw);
  assert.ok(result.includes('- [MCQ:D] rough endoplasmic reticulum\n'), result);
  assert.ok(result.includes('\n(iv) Describe the role of the tRNA.'), result);
  assert.ok(result.includes('\n(c) Give two differences.'), result);
  assert.ok(!/\[MCQ:D\][^\n]*\(iv\)/.test(result), result);
});

test('leaves a number and variable in ordinary prose unchanged', () => {
  const raw = 'A 3\nR is the radius of the orbit.';
  assert.equal(normalizeMCQOptions(raw), raw);
});

test('keeps flattened radical and variable rows as printed', () => {
  const raw = 'Radius?\r\r\nA \\sqrt[3]{2}\r\r\nR\r\r\nB \\sqrt[3]{16}\r\r\nR\r\r\nC 2\r\r\nR\r\r\nD x\r\r\ny';
  const out = normalizeMCQOptions(raw);
  assert.ok(!out.includes('\\frac'), out);
  assert.ok(out.includes('\\sqrt[3]{2}') && out.includes('\\sqrt[3]{16}'), out);
});

const optionsOf = (text) => [...text.matchAll(/^- \[MCQ:([A-Z])\] ?(.*)$/gm)].map((m) => `${m[1]} ${m[2]}`);

test('a list longer than E keeps every option apart', () => {
  // Edexcel GCSE French 2023 Q6
  const raw = 'Put a cross next to the three correct statements.\nA Dominica was hit first.\nB Schools stayed open.\nC The winds were light.\nD Nobody was hurt.\nE There was a power cut on one island.\nF Buildings were destroyed on all three islands.\nG There were floods in Guadeloupe.\nAnswer the following questions in English.\n\n(ii) What was cut?\n\n**[1 mark]**';
  const out = normalizeMCQOptions(raw);
  assert.deepEqual(optionsOf(out).map((o) => o[0]), [...'ABCDEFG']);
  assert.ok(out.includes('- [MCQ:G] There were floods in Guadeloupe.\n\nAnswer the following questions in English.'), out);
});

test('every part of a question keeps its own option list', () => {
  // Edexcel GCSE Business 2023 P2 Q2: the text after a list is the next part's
  const raw = '(a) Which two are documents?\n\n**[2 marks]**\nSelect two answers.\nA Application form\nB Curriculum vitae (CV)\nC Job autonomy\nD Letter of application\nE Person specification\n\n(b) Which two are services?\n\n**[2 marks]**\nA Accountancy\nB Biscuits\nC Furniture\nD Hairdressing\nE Shoes\nTable 1 contains financial information about a business.\n\n| | £ |\n| --- | --- |\n| Sales | 9 |\n\n(c) Calculate.\n\n![Diagram](c.png)';
  const out = normalizeMCQOptions(raw);
  assert.deepEqual(optionsOf(out).map((o) => o[0]), [...'ABCDEABCDE']);
  assert.ok(out.includes('- [MCQ:E] Shoes\n\nTable 1 contains'), out);
  assert.ok(out.startsWith('(a) Which two'), out);
  assert.ok(out.trimEnd().endsWith('(c) Calculate.\n\n![Diagram](c.png)'), out);
  assert.equal(normalizeMCQOptions(out), out);
});

test('letters that label rows are not options', () => {
  // CIE A-level Computer Science Nov 2020 P4 Q1 (a GANTT chart), MEI Further Jun 2019 Q3 (distances), AQA GCSE Biology Jun 2022 Q2 (a match-up)
  for (const raw of [
    'Complete the GANTT chart.\nA\nB\nC\nD\nE\nF\nWeek\n1 2 3 4 5\nnumber\n\n**[5 marks]**',
    'The table shows the distances.\nA B: 5; C: 8; D: 16\nB A: 5; C: 2\nC A: 8; B: 2; D: 8\nD A: 16; C: 8\nFig. 3',
    'Part of nerve pathway Name of part\nA\nReceptor\nB\nC\nSpinal cord\n\n(c) Next.',
    'Which is a cause?\nIncreased energy use leads to\nA\nfossil fuel extraction.\nIncreasing wealth leads to\nB\nretail facilities.\nPopulation growth leads to\nC\nfarming.\n\n(b) Next.',
  ]) {
    assert.equal(normalizeMCQOptions(raw), raw);
  }
});

test('a mark, an answer label or a part after the options is not in the last one', () => {
  const out = normalizeMCQOptions('Which is it?\n- [MCQ:A] one\n- [MCQ:B] two\n- [MCQ:C] three\n- [MCQ:D] four\n**[1 mark]**\n(ii) Name it.');
  assert.ok(out.includes('- [MCQ:D] four\n\n**[1 mark]**\n(ii) Name it.'), out);
  // A number of marks an option speaks of is the option's own
  assert.deepEqual(optionsOf(normalizeMCQOptions('Q\nA 10 marks\nB 20 marks\nC 30 marks')), ['A 10 marks', 'B 20 marks', 'C 30 marks']);
});

test('letters printed under their pictures name the picture above them', () => {
  // AQA A-level Physics Jun 2023 Q18
  const raw = `Which diagram?\n\n**[1 mark]**\n\n${[...'ABCD'].map((l, i) => `![Diagram](${i + 1}.png)\n\n${l}`).join('\n\n')}`;
  const out = normalizeMCQOptions(raw);
  assert.deepEqual(optionsOf(out), ['A ![Diagram](1.png)', 'B ![Diagram](2.png)', 'C ![Diagram](3.png)', 'D ![Diagram](4.png)']);
  assert.equal((out.match(/!\[/g) ?? []).length, 4, out);
  const below = `Which diagram?\n\n${[...'ABCD'].map((l, i) => `${l}\n\n![Diagram](${i + 1}.png)`).join('\n\n')}`;
  assert.deepEqual(optionsOf(normalizeMCQOptions(below)), ['A ![Diagram](1.png)', 'B ![Diagram](2.png)', 'C ![Diagram](3.png)', 'D ![Diagram](4.png)']);
});

test('options printed on one line are options, a sentence about points is not', () => {
  assert.deepEqual(optionsOf(normalizeMCQOptions('¿Quién?\nA Lucía B Hugo C Elena D Alejandro')), ['A Lucía', 'B Hugo', 'C Elena', 'D Alejandro']);
  for (const raw of ['A line through B and C meets the circle at D again.', 'A curve passes through B , C and D as shown']) assert.equal(normalizeMCQOptions(raw), raw);
});

test('a part with the number AQA prints ends a list of options and is no option', () => {
  const out = normalizeMCQOptions('**01.1** Which is it?\nA Anicca\nB Arhat\nC Skandha\nD Sunyata\n**[1 mark]**\n**01.2** Name it.');
  assert.deepEqual(optionsOf(out), ['A Anicca', 'B Arhat', 'C Skandha', 'D Sunyata']);
  assert.ok(out.includes('**01.2** Name it.'), out);
  const pictures = '**01.1** Which graph is right?\n![Diagram](1.png)\n**01.2** Draw one of them.\n![Diagram](2.png)\n![Diagram](3.png)\n![Diagram](4.png)';
  assert.equal(optionsOf(normalizeMCQOptions(pictures)).length, 0);
});
