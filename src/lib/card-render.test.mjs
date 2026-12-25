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
