// A card's text as the app's own component renders it, for what is set by
// its styles and plugins and not by the text the other tests read.
import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { createRequire } from 'node:module';
import { build } from 'esbuild';

const root = path.resolve(import.meta.dirname, '../..');

const { outputFiles } = await build({
  stdin: {
    contents: `
      import { createElement } from 'react';
      import { renderToStaticMarkup } from 'react-dom/server';
      import { ExamMarkdownRenderer } from '@/components/common/ExamMarkdownRenderer';
      export const shown = (content) => renderToStaticMarkup(createElement(ExamMarkdownRenderer, { content }));`,
    resolveDir: root,
    loader: 'tsx',
  },
  bundle: true,
  write: false,
  platform: 'node',
  format: 'cjs',
  jsx: 'automatic',
  alias: { '@': path.join(root, 'src') },
  loader: { '.css': 'empty', '.woff': 'empty', '.woff2': 'empty', '.ttf': 'empty' },
  logLevel: 'silent',
});
const component = { exports: {} };
new Function('module', 'exports', 'require', outputFiles[0].text)(component, component.exports, createRequire(import.meta.url));
const { shown } = component.exports;

test('code words are shown without backticks', () => {
  const html = shown('The field `CostPerMonth` is a real number.');
  assert.match(html, /<code[^>]*>CostPerMonth<\/code>/);
  // The typography plugin adds backticks around code unless told not to
  assert.match(html, /prose-code:before:content-none/);
  assert.match(html, /prose-code:after:content-none/);
});

test('a table heading keeps its small letters', () => {
  const html = shown('| Volume of gas / cm³ | pH |\n| --- | --- |\n| 12 | 7 |');
  const heads = html.match(/<th\b[^>]*>/g) ?? [];
  assert.equal(heads.length, 2);
  for (const head of heads) assert.doesNotMatch(head, /\buppercase\b/);
  assert.match(html, />pH</);
});

test('a table without a heading row shows no empty one', () => {
  assert.doesNotMatch(shown('|  |  |\n| --- | --- |\n| Mass | 12 g |'), /<thead/);
  assert.match(shown('| Item | Mass |\n| --- | --- |\n| Pen | 12 g |'), /<thead/);
});

test('bold and italics inside a sentence are shown', () => {
  const html = shown('Which is **not** a theme of *Hamlet*?');
  assert.match(html, /<strong>not<\/strong>/);
  assert.match(html, /<em>Hamlet<\/em>/);
});

test('words written as maths are shown in the type of the text', () => {
  const plain = (content, expected) => {
    const html = shown(content);
    assert.doesNotMatch(html, /katex/, content);
    assert.match(html.replace(/\u2003/g, ' '), expected, content);
  };
  plain('$\\underline{\\text{Design}}$', /<u>Design<\/u>/);
  plain('and there $\\underline{\\text{so shall } \\mathrm{I} \\text{ go}}$?', /and there <u>so shall I go<\/u>\?/);
  plain('$\\text{Zoo}(\\underline{\\text{ZooName}}$, Address)', /Zoo\(<u>ZooName<\/u>, Address\)/);
  plain('does a $\\text{funicular}^{1}$ become a lift?', /does a funicular<sup>1<\/sup> become a lift\?/);
  plain('$\\text{tinnitus}^{2} (.)$ and have never', /tinnitus<sup>2<\/sup> \(\.\) and have never/);
  plain('${}^{2}\\text{tinnitus}$: ringing in the ears', /<sup>2<\/sup>tinnitus: ringing/);
  plain('• $\\text{€}1 = \\text{£}0.90$,', /€1 = £0\.90,/);
  plain('$\\mathbf{G}:\\quad =$ my Yorkshire roots', /<strong>G<\/strong>: = my Yorkshire roots/);
});

test('formulas stay maths', () => {
  for (const content of ['$\\text{EDTA}^{4-}(\\text{aq})$', '${}^{4}\\text{He}$', '$\\text{£}x$', '$\\underline{A}$', '$v = 4\\,\\text{m s}^{-1}$', '$\\text{Cu}^{2+}$', '$\\text{area} = 12\\text{ cm}^{2}$']) {
    assert.match(shown(content), /katex/, content);
  }
});

test('a table heading is drawn over the columns it covers', () => {
  const row = (html, n) => (html.match(/<tr\b[\s\S]*?<\/tr>/g) ?? [])[n].match(/<t[hd]\b[^>]*>/g);
  const trace = shown('|  |  |  | `data` |||||\n| --- | --- | --- | --- | --- | --- | --- | --- |\n| `x` | `item` | `y` | `0` | `1` | `2` | `3` | `4` |\n|  |  |  |  |  |  |  |  |');
  assert.equal(row(trace, 0).length, 4);
  assert.match(row(trace, 0)[3], /colspan="5"/i);
  assert.equal(row(trace, 1).length, 8);
  // A cell that is only empty stays a cell
  assert.equal(row(trace, 2).length, 8);
  const middle = shown('| Current | Mass / g ||| Force |\n| --- | --- | --- | --- | --- |\n|  | 1 | 2 | Mean |  |');
  assert.match(row(middle, 0)[1], /colspan="3"/i);
  assert.equal(row(middle, 0).length, 3);
  assert.doesNotMatch(row(middle, 0)[2], /colspan/i);
});

test('paragraphs set apart on the page stay apart', () => {
  assert.equal((shown('One.\n\nTwo.').match(/<p\b/g) ?? []).length, 2);
});

const bare = (html) => html.replace(/<annotation[\s\S]*?<\/annotation>/g, '').replace(/<[^>]+>/g, '');

test('a chemical equation is set in one type', () => {
  const html = shown('2 KOH $+ \\mathrm{H}_2\\text{SO}_4 \\rightarrow \\mathrm{K}_2\\text{SO}_4 + 2 \\mathrm{H}_2\\mathrm{O}$');
  assert.match(html, /<annotation[^>]*>2\\text\{KOH\} \+ ?\\mathrm/);
  const two = shown('NaOH(aq) $+$ HCl(aq) $\\rightarrow$ NaCl(aq) $+ \\mathrm{H}_2\\mathrm{O}(\\mathrm{l})$ is exothermic.');
  assert.equal((two.match(/<annotation/g) ?? []).length, 1);
  assert.match(two, /is exothermic\./);
  // The letter of an option is no part of it
  assert.match(shown('A $\\mathrm{C}_6\\mathrm{H}_{12} \\rightarrow 6\\text{CO}_2$'), />A </);
});

test('a sign between words is set as they are', () => {
  assert.doesNotMatch(shown('Try the onion $+$ pickle slider.'), /katex/);
  assert.match(shown('Write **M $+$ O** for both.'), /<strong>M \+ O<\/strong>/);
  assert.doesNotMatch(shown('**A**:  $/\\text{ʌ}/$?'), /katex/);
  assert.equal(bare(shown('ethene $+$ oxygen $\\rightarrow$ water')).trim(), 'ethene + oxygen → water');
  // A formula keeps its own
  assert.match(shown('Solve $x + 2 = 5$.'), /katex/);
});

test('a bracket the sentence opens is closed in its type', () => {
  const html = shown('[specific heat capacity of water $= 4200 \\mathrm{J}/\\text{kg}^{\\mathrm{o}}\\mathrm{C}]$');
  assert.match(html, /<annotation[^>]*>= 4200\\,\\mathrm\{J\}\/\\text\{kg\}\^\{\\circ\}\\mathrm\{C\}<\/annotation>/);
  assert.match(bare(html), /\]$/);
  assert.match(shown('$f(x) = (x + 1)$'), /<annotation[^>]*>f\(x\) = \(x \+ 1\)</);
});

test('a value stays on the line of its symbol', () => {
  assert.match(shown('Relative atomic masses: H = 1  O = 16'), /O\u00a0=\u00a016/);
});

test('a formula with a line to itself is set at full size', () => {
  const alone = shown('Show that\n$x = \\frac{1}{2^{3x}}$\nfor all x');
  assert.match(alone, /displaystyle/);
  assert.doesNotMatch(shown('Show that $x = \\frac{1}{2}$ here'), /displaystyle/);
  assert.doesNotMatch(shown('- $\\frac{1}{2}$\n- $\\frac{1}{3}$'), /displaystyle/);
});

test('an amount and a rank are set as text on one line', () => {
  assert.match(shown('an overdraft of £65 000 and 25 cm of wire'), /£65\u00a0000 and 25\u00a0cm of wire/);
  assert.match(shown('the $7^{\\text{th}}$ highest'), /7<sup>th<\/sup> highest/);
});

test("a source's line numbers stand apart from its text", () => {
  const html = shown('announced a bonus for lorry 5 │ drivers joining.\n10 │ **keep** the shelves full');
  assert.match(html, /for lorry <span class="[^"]*" title="Line 5">5<\/span>drivers joining/);
  assert.match(html, /title="Line 10">10<\/span><strong>keep/);
  assert.doesNotMatch(html, /│/);
});

test('a counted line of verse stands in the column of its neighbours', () => {
  const inMargin = (n) => new RegExp(`<span class="float-right [^"]*" title="Line ${n}">${n}</span>`);
  const poem = shown('Take, O, take those lips away,\nThat so sweetly were forsworn;\n5 │ And those eyes, the break of day,\n**[15 marks]**');
  assert.match(poem, inMargin(5));
  // The end of a scene may run on, its number within the sentence.
  const scene = shown(`HAMLET\u2003\u2003I humbly thank you.\n5 │ \u2003\u2003How does your honour?\n10 │ OPHELIA\u2003\u2003My lord, I have remembrances.\nHAMLET\u2003\u2003God hath given you one 15 │ face, and you make yourselves another.`);
  assert.match(scene, inMargin(5));
  assert.match(scene, inMargin(10));
  assert.doesNotMatch(scene, inMargin(15));
  // Prose that runs on under its heading keeps its numbers in its sentences.
  const prose = shown(`**Extract E**\n5 │ ${'The payment was made to every driver who joined. '.repeat(4)}\nAnd so 10 │ it went on.`);
  assert.doesNotMatch(prose, /float-right/);
});

test('a line of verse set in from its neighbours stays set in', () => {
  const EM = '\u2003';
  const html = shown(`The future in the instant.\n${EM.repeat(4)}*My dearest* love,\nDuncan comes here tonight.\n5 │ ${EM.repeat(3)}And when goes hence?`);
  assert.match(html, /padding-left:5em;text-indent:-1em"><em>My dearest<\/em> love/);
  // The number stands in the margin and takes no room from the line's own.
  assert.match(html, /padding-left:4em;text-indent:-1em"><span class="float-right [^"]*" title="Line 5">5<\/span>And when/);
  assert.match(shown(`Enter two\n${EM.repeat(3)}*Exit Katherina*`), /padding-left:4em;text-indent:-1em"><em>Exit/);
});

test('a star the paper prints is shown and is no bullet', () => {
  const html = shown('(a) Name it.\n\\*(b) Interactions make the beam visible.\n\\* la pression = pressure');
  assert.match(bare(html), /\*\(b\) Interactions/);
  assert.match(bare(html), /\* la pression/);
  assert.doesNotMatch(html, /<li|\\\*/);
});

test('a formula with no maths letters is in the type of the words around it', () => {
  const plain = (md) => assert.match(shown(md), /class="katex katex-plain"/, md);
  const maths = (md) => assert.doesNotMatch(shown(md), /katex-plain/, md);
  plain('a setting of 5 ms $\\text{cm}^{-1}$');
  plain('a gain of $10 \\mathrm{V} \\text{cm}^{-1}$');
  plain('$\\text{MgCO}_3 \\rightarrow$ MgO $+ \\text{CO}_2$');
  plain('| Country | Change |\n| --- | --- |\n| Estonia | $+28.8$ |');
  plain('the addition $(+)$ operator');
  plain('$1.6 \\times 10^{-19}$ C');
  maths('where $v = 5$');
  maths('$\\frac{1}{2}$ of it');
  maths('the matrix $\\mathbf{M}$');
  maths('$\\sqrt{2}$');
  assert.match(shown('rms voltage / $\\mathbf{V}$: 14'), /rms voltage \/ V: 14/);
});

test('what an equation is of stays on its line', () => {
  assert.match(shown('$(M_r)$: MgO $= 40.3\\quad \\text{CO}_2 = 44.0$'), / MgO\u00a0<span class="katex/);
  assert.match(shown('the mass $m$ is given'), /the mass <span/);
});

test('a value beside an equation is a formula of its own', () => {
  const html = shown('$\\text{CO}_2 \\rightleftharpoons \\text{CO} \\qquad \\Delta H = +206$');
  assert.equal((html.match(/class="katex katex-plain"/g) ?? []).length, 1);
  assert.equal((html.match(/class="katex"/g) ?? []).length, 1);
  assert.match(shown('| Rate / $\\mathbf{dm}^{\\mathbf{-3}}$ |\n| --- |\n| 1 |'), /katex-plain/);
});

test('a line of verse too wide for the card goes on under itself', () => {
  const html = shown('OLD MAN\u2003\u2003Threescore and ten I can remember well;\n\u2003\u2003Hours dreadful and things strange; but this sore night\nExeunt');
  assert.match(html, /<span class="block" style="padding-left:3em;text-indent:-3em">OLD MAN\u2003\u2003Threescore/);
  assert.match(html, /<span class="block" style="padding-left:3em;text-indent:-1em">Hours dreadful and things strange; but this sore night<\/span>Exeunt/);
  // Its words are free to part from each other
  assert.doesNotMatch(shown('OLD MAN\u2003\u2003’Tis said they eat each other.\n\u2003\u2003It is so.'), /said\u00a0they/);
});
