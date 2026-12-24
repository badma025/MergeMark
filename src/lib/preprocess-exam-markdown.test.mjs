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
    // (A unit's thin space aside, which has a test of its own below)
    assert.equal(displayMarkdown(card).replaceAll('\\,', ' '), card);
  }
});

test('an index or a unit outside its maths is joined to it', async () => {
  const { displayMarkdown } = await import('./display-markdown.ts');
  assert.equal(displayMarkdown(String.raw`It is $4.0 \times 10$−6 \text{kg} here`), String.raw`It is $4.0 \times 10^{-6}$ \text{kg} here`.replace(String.raw`$ \text{kg}`, String.raw`\ \text{kg}$`));
  assert.equal(displayMarkdown(String.raw`$7.1\text{C} \text{kg}$−1`), String.raw`$7.1\text{C}\,\text{kg}^{-1}$`);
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

test('the terms of a word bank keep to one line each', async () => {
  const { displayMarkdown } = await import('./display-markdown.ts');
  // CIE Computer Science Jun 2023 P1 Q4
  const gap = '\u2003\u2003';
  assert.equal(displayMarkdown(`Use the terms.\napplication${gap}assembly language${gap}central processing unit (CPU)`), `Use the terms.\napplication${gap}assembly\u00a0language${gap}central\u00a0processing\u00a0unit\u00a0(CPU)`);
  // A sentence beside its line number wraps as any other
  const line = `they help existing restaurant chains reach customers further away,${gap}5`;
  assert.equal(displayMarkdown(line), line);
});

test('a table printed without a heading row shows none', async () => {
  const { isEmptyTableHead } = await import('./preprocess-exam-markdown.ts');
  const th = (...children) => ({ type: 'element', tagName: 'th', children });
  const head = (...cells) => ({ children: [{ type: 'element', tagName: 'tr', children: cells }] });
  assert.equal(isEmptyTableHead(head(th(), th())), true);
  assert.equal(isEmptyTableHead(head(th(), th({ type: 'text', value: 'Mass (kg)' }))), false);
  assert.equal(isEmptyTableHead(undefined), false);
});

test('units keep the spaces they are printed with', async () => {
  const { displayMarkdown: shown } = await import('./display-markdown.ts');
  assert.equal(shown('at $5 \\mathrm{m} \\mathrm{s}^{-2}$ down'), 'at $5\\,\\mathrm{m}\\,\\mathrm{s}^{-2}$ down');
  assert.equal(shown('of $1.42 \\times 10^{-11} \\text{year}^{-1}$'), 'of $1.42 \\times 10^{-11}\\,\\text{year}^{-1}$');
  assert.equal(shown('$8 \\mathrm{g}/\\text{dm}^{3}$'), '$8\\,\\mathrm{g}/\\text{dm}^{3}$');
  // Formulae set tight, and words that bring their own spaces, stay as they are
  assert.equal(shown('$\\mathrm{H}_2\\mathrm{O}$ and $2x \\text{ for } x$'), '$\\mathrm{H}_2\\mathrm{O}$ and $2x \\text{ for } x$');
  // Amounts of money are no maths
  assert.equal(shown('from \\$5 to \\$6 \\text{m}'), shown('from \\$5 to \\$6 \\text{m}').replace('\\,', ' '));
});

test('two tables one after the other stay two', async () => {
  const { displayMarkdown: shown } = await import('./display-markdown.ts');
  // Eduqas Computer Science 2024 C1 Q2: a truth table each for (i) and (ii)
  const table = (...rows) => ['| Input | Output |', '| --- | --- |', ...rows].join('\n');
  const card = `${table('| 0 | 1 |')}\n\n${table('| 0 | 0 |')}`;
  assert.equal(shown(card), card);
  // Rows a blank line parts are still one table
  assert.equal(shown(`${table('| 0 | 1 |')}\n\n| 1 | 0 |`), table('| 0 | 1 |', '| 1 | 0 |'));
});

test('no line starts with the punctuation of the one before', async () => {
  const { keepFrenchSpacing, remarkKeepPunctuation } = await import('./remark-keep-punctuation.ts');
  const text = (value) => ({ type: 'text', value });
  const maths = (value) => ({ type: 'inlineMath', value });
  const shown = (...children) => {
    const tree = { type: 'root', children: [{ type: 'paragraph', children }] };
    remarkKeepPunctuation()(tree);
    return tree.children[0].children.map((c) => (c.type === 'held' ? `<${c.children.map((k) => k.value).join('|')}>` : c.value));
  };
  // AQA Physics Jun 2017 P2 Q8: "… J kg⁻¹ K⁻¹" with its full stop on the next line
  assert.deepEqual(shown(text('water is '), maths('4200\\,\\mathrm{J}\\,\\text{kg}^{-1}'), text('. Then')), ['water is ', '<4200\\,\\mathrm{J}\\,\\text{kg}^{-1}|.>', ' Then']);
  assert.deepEqual(shown(text('the point ('), maths('x'), text(')')), ['the point ', '<(|x|)>']);
  assert.deepEqual(shown(text('when '), maths('x'), text(' is')), ['when ', 'x', ' is']);
  assert.deepEqual(shown(text('[MCQ:A]'), maths('x'), text('[1 mark]')), ['[MCQ:A]', 'x', '[1 mark]']);
  // A long formula still breaks after its operators
  const long = 'a + b + c + d + e + f + g + h + i + j + k + l + m + n + o + p + q + r + s';
  assert.deepEqual(shown(maths(long), text('.')), [long, '.']);
  // French
  assert.equal(keepFrenchSpacing('les « gilets jaunes » : où ? Ici !'), 'les «\u00a0gilets jaunes\u00a0»\u00a0: où\u00a0? Ici\u00a0!');
  assert.equal(keepFrenchSpacing('a ratio of 2 :3'), 'a ratio of 2 :3');
});
