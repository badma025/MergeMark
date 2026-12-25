/**
 * Sets words that are written as maths in the card's own type.
 *
 * The import writes what Markdown has no sign for as maths: an underlined
 * heading is `$\underline{\text{Design}}$`, a word with the number of its
 * footnote `$\text{funicular}^{1}$`, a rate of exchange `$\text{€}1 =
 * \text{£}0.90$`. KaTeX sets all of it in its serif type, in the middle of a
 * sentence that is not. A formula made of nothing but words, prices and
 * footnote numbers becomes text again; anything else is left alone.
 */
import type { PhrasingContent, Root } from 'mdast';
import { visit } from 'unist-util-visit';

type Words = { type: string; value?: string; data?: { hName: string }; children?: Words[] };

const text = (value: string): Words => ({ type: 'text', value });
const styled = (type: string, hName: string, children: Words[]): Words => ({ type, data: { hName }, children });

/** The words of `tex`, or null if some of it is maths. */
function words(tex: string, underlined: boolean): Words[] | null {
  const out: Words[] = [];
  let rest = tex;
  while (rest) {
    let m: RegExpExecArray | null;
    if (!underlined && (m = /^\\underline\{((?:[^{}]|\{[^{}]*\})*)\}/.exec(rest))) {
      const inner = words(m[1], true);
      if (!inner) return null;
      out.push(styled('underline', 'u', inner));
    } else if ((m = /^(?:\{\})?\^\{?(\d{1,2})\}?(?=\\text\{[A-Za-z’'-]{4,}\})/.exec(rest))) {
      out.push(styled('footnote', 'sup', [text(m[1])]));
    } else if ((m = /^\\text\{([A-Za-z’'-]{4,})\}\^\{?(\d{1,2})\}?(?![\d+-])/.exec(rest))) {
      out.push(text(m[1]), styled('footnote', 'sup', [text(m[2])]));
    } else if ((m = /^\\text\{([^{}$\\]*)\}/.exec(rest)) || (underlined && (m = /^\\mathrm\{([aIA])\}/.exec(rest)))) {
      out.push(text(m[1]));
    } else if ((m = /^\\(?:quad|qquad)\b\s*/.exec(rest))) {
      out.push(text('\u2003'));
    } else if ((m = /^\\ /.exec(rest))) {
      out.push(text(' '));
    } else if ((m = /^\s+/.exec(rest))) {
      // (Inside one rule the words bring their own spaces.)
      if (!underlined) out.push(text(' '));
    } else if ((m = /^[\d.,:;()=/+-]+/.exec(rest))) {
      out.push(text(m[0].replace(/-/g, '−')));
    } else {
      return null;
    }
    rest = rest.slice(m[0].length);
  }
  return out;
}

/** What `tex` prints, if that is no maths. */
export function wordsInMath(tex: string): PhrasingContent[] | null {
  const value = tex.trim();
  // The speaker of a transcript whose words run on from the last one's: "G: ="
  const speaker = /^\\mathbf\{([A-Z])\}:\\quad\s*(=|\/\/)?$/.exec(value);
  if (speaker) {
    return [{ type: 'strong', children: [{ type: 'text', value: speaker[1] }] }, { type: 'text', value: `:\u2003${speaker[2] ?? ''}` }];
  }
  // The rank of something: "the 7th highest"
  const ordinal = /^([\d/]+)\s*\^\{?\\(?:text|mathrm)\{(st|nd|rd|th)\}\}?$/.exec(value);
  if (ordinal) return [text(ordinal[1]), styled('footnote', 'sup', [text(ordinal[2])])] as PhrasingContent[];
  const underlined = /\\underline\{(?:[^{}]|\{[^{}]*\})*\\text\{/.test(value);
  const footnote = /\\text\{[A-Za-z’'-]{4,}\}\^\{?\d{1,2}\}?(?![\d+-])/.test(value) || /^(?:\{\})?\^\{?\d{1,2}\}?\\text\{[a-z][A-Za-z’'-]{3,}\}/.test(value);
  const prices = /\\text\{[£€]\}\s*\d/.test(value) && !/\\text\{[^£€]/.test(value);
  // How a word is said: "/ʌ/"
  const said = /^\/\s*\\text\{[^{}]*[^\x00-\x7F][^{}]*\}\s*\/$/.test(value);
  if (!underlined && !footnote && !prices && !said) return null;
  return words(value, false) as PhrasingContent[] | null;
}

/** The unit a heading of values names after its stroke: "voltage / V". */
const UNIT_RE = /^\\math(?:bf|rm)\{([A-Za-zΩ]{1,3})\}$/;

export function remarkWordsInMath() {
  return (tree: Root) => {
    visit(tree, 'inlineMath', (node, index, parent) => {
      if (!parent || index === undefined) return;
      const { value } = node as { value: string };
      const before = parent.children[index - 1];
      const unit = before?.type === 'text' && /\p{L} ?\/ ?$/u.test(before.value) ? UNIT_RE.exec(value.trim()) : null;
      const plain = unit ? ([text(unit[1])] as PhrasingContent[]) : wordsInMath(value);
      if (!plain) return;
      parent.children.splice(index, 1, ...plain);
      return index + plain.length;
    });
  };
}
