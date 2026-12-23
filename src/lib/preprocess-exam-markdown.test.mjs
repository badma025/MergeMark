import assert from 'node:assert/strict';
import test from 'node:test';
import { healLatexDelimiters, stripOrphanedDollars } from './preprocess-exam-markdown.ts';

test('a minus touching an opening dollar moves inside the maths', () => {
  const out = healLatexDelimiters(String.raw`A −$7.1\times10^{7}$ C`);
  assert.ok(out.includes(String.raw`A $-7.1`) && !out.includes('−-'), out);
  assert.ok(healLatexDelimiters(String.raw`(−$x$)`).includes(String.raw`($-x$)`));
  // A spaced dash is prose punctuation: it is left as printed.
  const prose = healLatexDelimiters(String.raw`the force – $F$ – acts`);
  assert.ok(prose.includes(String.raw`force – $F$`), prose);
  // The fixture physics '18 Q17 card (before the layout put the minus in the
  // maths): the option line must stay an option line.
  const option = String.raw`- [MCQ:A] – $6.76 \times 10^{14}$ J`;
  assert.ok(healLatexDelimiters(option).includes(option), healLatexDelimiters(option));
  // A dash before a CLOSING dollar is maths inside its span.
  assert.ok(healLatexDelimiters(String.raw`$a -$ b $c$`).includes(String.raw`$a -$ b $c$`));
});

test('an inline formula ending a line keeps its span before a display block', () => {
  // Core Pure 2023 Q4: the sentence ends in $n \in \mathbb{N}$ and the matrix
  // identity follows as its own (display) line.
  const card = String.raw`Prove by induction that for $n \in \mathbb{N}$` + '\n' +
    String.raw`$\begin{pmatrix}1 & -2 \\ 0 & 1\end{pmatrix}^{n} = \begin{pmatrix}1 & -2n \\ 0 & 1\end{pmatrix}$`;
  const out = healLatexDelimiters(card);
  assert.ok(!out.includes('$$$'), out);
  assert.ok(out.includes(String.raw`$n \in \mathbb{N}$`), out);
  assert.ok(/\$\$\\begin\{pmatrix\}1 & -2 \\\\ 0 & 1\\end\{pmatrix\}\^\{n\}/.test(out), out);
});

test('a stray single dollar beside a double dollar on one line is still repaired', () => {
  assert.equal(stripOrphanedDollars('$$ x = 1 $$ $'), '$$ x = 1 $$');
  assert.equal(stripOrphanedDollars('$ $$ x = 1 $$'), '$$ x = 1 $$');
});

test('maths that is well formed is shown as stored', async () => {
  const { displayMarkdown } = await import('./display-markdown.ts');
  for (const card of [
    // Edexcel D1 Jun 2022 Q4, Eduqas GCSE Maths 2023 Q10: negative numbers in neighbouring cells
    '| $x$ | $-2$ | $-1$ | 0 |\n| --- | --- | --- | --- |\n| $y$ | $-19.9$ | $-0.76$ V | 3 |',
    // OCR B Chemistry Jun 2022 Q24, Q29: a unit or a formula after other maths
    String.raw`What is correct about $10 \text{cm}^{3}$ of 0.1 mol $\text{dm}^{-3}$ solutions of each acid?`,
    String.raw`$\mathrm{V}^{3+}$ will change into $\mathrm{V}^{2+}$ and $\text{VO}^{2+}$.`,
    // Edexcel Further Jun 2019 Q1: moduli are not table borders
    'Given that\n$| z - 3 | = 4 | z + 1 |$\n\n(a) show that it is a circle.',
    // AQA Biology Jun 2020 and Physics Jun 2022 Q6: a range is not a power of ten
    'Explain this (lines 10–14).',
    'B 10-100 N m',
    'It lasts 10-15 minutes.',
    String.raw`$\text{americium}-241$ decays.`,
    String.raw`Given $x = 3.$ Find the value of $y$.`,
    'Consumers aged 40–59 years are the largest group.',
  ]) {
    assert.equal(displayMarkdown(card), card);
  }
});

test('an index or a unit outside its maths is joined to it', async () => {
  const { displayMarkdown } = await import('./display-markdown.ts');
  assert.equal(displayMarkdown(String.raw`It is $4.0 \times 10$−6 \text{kg} here`), String.raw`It is $4.0 \times 10^{-6}$ \text{kg} here`.replace(String.raw`$ \text{kg}`, String.raw`\ \text{kg}$`));
  assert.equal(displayMarkdown(String.raw`$7.1\text{C} \text{kg}$−1`), String.raw`$7.1\text{C} \text{kg}^{-1}$`);
  // A subtraction stays one
  assert.equal(displayMarkdown('Work out $x$ -5 now'), 'Work out $x$ -5 now');
});

test('a vector in a sentence stays in it, one on its own line is set apart', async () => {
  const { displayMarkdown } = await import('./display-markdown.ts');
  // CIE P3 Jun 2023 Q6
  const inline = String.raw`The position vectors are $OA = \begin{pmatrix}2 \\ 1\end{pmatrix}$, $OB = \begin{pmatrix}4 \\ 3\end{pmatrix}$ and $OC = \begin{pmatrix}3 \\ -2\end{pmatrix}$.`;
  assert.equal(displayMarkdown(inline), inline);
  const several = String.raw`$OA = \begin{pmatrix}2 \\ 1\end{pmatrix}$, $OB = \begin{pmatrix}4 \\ 3\end{pmatrix}$ and $OC = \begin{pmatrix}3 \\ -2\end{pmatrix}$.`;
  assert.equal(displayMarkdown(several), several);
  assert.equal(displayMarkdown(String.raw`Given that` + '\n' + String.raw`$\mathbf{A} = \begin{pmatrix}18 & 5 \\ 8 & 6\end{pmatrix}$.`), String.raw`Given that` + '\n\n' + String.raw`$$\mathbf{A} = \begin{pmatrix}18 & 5 \\ 8 & 6\end{pmatrix}.$$`);
  // Edexcel M3 Jun 2004 Q3 (scanned): a sentence with an equals sign is not an equation
  assert.equal(displayMarkdown('Find\n\n(a) the speed of P when x = 2,\n\n**[7 marks]**'), 'Find\n\n(a) the speed of P when x = 2,\n\n**[7 marks]**');
});
