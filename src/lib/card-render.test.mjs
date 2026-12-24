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
