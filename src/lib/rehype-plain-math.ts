/**
 * Sets a formula that holds no maths letters in the card's own type.
 *
 * The import writes a unit, a chemical formula or a value with a power as
 * maths, for its raised and lowered figures. KaTeX sets it in its serif type:
 * "5 ms" in the card's and "cm⁻¹" beside it in another. Where every sign of a
 * formula is one that text has too, and it has no italic letter, fraction,
 * root or tall bracket, it takes the class `katex-plain` (`index.css`).
 */
import type { Element, ElementContent, Root } from 'hast';
import { visit } from 'unist-util-visit';

/** What only KaTeX's own type sets: italic letters, functions, what is built up, and bold letters (a matrix, a vector). */
const MATHS = new Set(['mathnormal', 'mathbf', 'boldsymbol', 'mathcal', 'mathbb', 'mathfrak', 'mathit', 'textit', 'mop', 'op-symbol', 'mfrac', 'sqrt', 'delimsizing', 'mtable', 'accent', 'overline', 'underline', 'stretchy', 'x-arrow', 'amsrm', 'mathboxsf', 'nulldelimiter']);
const PLAIN_RE = /^[\p{L}\p{M}\d\s.,:;!?'’"“”()[\]/%+=<>*&#@~|£$€…·•×÷±−–—‐‑°′″→←↑↓⇌\u200b\u2009-]*$/u;

const classes = (node: Element) => (Array.isArray(node.properties?.className) ? (node.properties.className as string[]) : []);

function plain(node: ElementContent): boolean {
  if (node.type === 'text') return PLAIN_RE.test(node.value);
  if (node.type !== 'element' || node.tagName === 'svg') return false;
  // (Bold letters side by side are a heading's: "CO₂ emissions".)
  const heading = classes(node).includes('mathbf') && node.children.every((c) => c.type === 'text' && (c.value.length > 1 || !/\p{L}/u.test(c.value)));
  return !classes(node).some((c) => MATHS.has(c) && !(heading && c === 'mathbf')) && node.children.every(plain);
}

export function rehypePlainMath() {
  return (tree: Root) => {
    visit(tree, 'element', (node) => {
      if (!classes(node).includes('katex')) return;
      const shown = node.children.find((c): c is Element => c.type === 'element' && classes(c).includes('katex-html'));
      if (shown && plain(shown)) node.properties.className = [...classes(node), 'katex-plain'];
    });
  };
}
