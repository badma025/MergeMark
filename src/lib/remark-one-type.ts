/**
 * Sets an equation in one type.
 *
 * The import writes as maths only what needs it, so an equation of plain and
 * raised letters comes out in two types: "2 KOH" in the card's own and
 * "+ H₂SO₄ → K₂SO₄" in KaTeX's, or the plus of "onion + pickle" in KaTeX's
 * between two words that are not. A chemical equation goes to maths whole; a
 * sign between words becomes text. A formula with a line to itself is set at
 * full size, as papers set it, and a value stays on one line.
 */
import type { Root } from 'mdast';
import { visit } from 'unist-util-visit';

type Child = { type: string; value?: string; data?: Record<string, unknown>; children?: Child[] };

/** Signs that text has as well. */
const SIGNS: Record<string, string> = {
  '+': '+',
  '=': '=',
  '-': '−',
  '\\times': '×',
  '\\div': '÷',
  '\\pm': '±',
  '\\rightarrow': '→',
  '\\rightleftharpoons': '⇌',
};
const NO_BREAK_SPACE = '\u00a0';

const RAISED_O_RE = /\^\{?\\mathrm\{o\}\}?(?=\s*\\(?:mathrm|text)\{C\})/g;
const ARROW_RE = /\\(?:rightarrow|rightleftharpoons|xrightarrow)(?![A-Za-z])/;
const OPENS_WITH_SIGN_RE = /^\s*(?:\\q?quad\s*)*(?:\+|\\(?:rightarrow|rightleftharpoons|xrightarrow)(?![A-Za-z]))/;
/** A sign, with the number of molecules that follow it: "→ 2". */
const ENDS_IN_SIGN_RE = /(?:\+|\\(?:rightarrow|rightleftharpoons)|\\xrightarrow\{(?:[^{}]|\{[^{}]*\})*\})\s*(?:\\q?quad\s*)*\d*\s*$/;
/** "2 NaOH(aq)", "HCl": elements, or groups of them in brackets. */
const FORMULA = String.raw`(\d+ ?)?((?:[A-Z][a-z]?|\((?:[A-Z][a-z]?)+\))+)(\((?:aq|s|l|g)\))?`;
const FORMULA_LAST_RE = new RegExp(String.raw`(^|\s)${FORMULA}\s*$`);
const FORMULA_FIRST_RE = new RegExp(String.raw`^\s*${FORMULA}(?=\s|$|[,.;])`);

const isMath = (c: Child | undefined): c is Child & { value: string } => c?.type === 'inlineMath';
const isText = (c: Child | undefined): c is Child & { value: string } => c?.type === 'text';
/** The formula `value`, set as `like` is. (What is shown is the copy in `data`.) */
const maths = (like: Child, value: string): Child => ({ ...like, value, data: { ...like.data, hChildren: [{ type: 'text', value }] } });
const asMath = (count: string | undefined, formula: string, state: string | undefined) => `${count?.trim() ?? ''}\\text{${formula}}${state ? `(\\text{${state.slice(1, -1)}})` : ''}`;

/** Closing brackets of `value` that nothing in it opens, and opening ones nothing closes. */
function looseBrackets(value: string): { open: string; close: string } {
  if (/\\(?:left|right|begin)/.test(value)) return { open: '', close: '' };
  const count = (c: string) => value.split(c).length - 1;
  const last = value.trimEnd().slice(-1);
  const first = value.trimStart()[0];
  return {
    open: (first === '(' && count('(') > count(')')) || (first === '[' && count('[') > count(']')) ? first : '',
    close: (last === ')' && count(')') > count('(')) || (last === ']' && count(']') > count('[')) ? last : '',
  };
}

/** The bracket a sentence opens before a formula closes in the sentence's type: "[c = 4200 J/kg °C]". */
function bracketsOutside(children: Child[]): Child[] {
  return children.flatMap((child) => {
    if (!isMath(child)) return [child];
    const { open, close } = looseBrackets(child.value);
    if (!open && !close) return [child];
    const value = child.value.trim().slice(open.length, close ? -1 : undefined);
    if (!value.trim()) return [child];
    return [...(open ? [{ type: 'text', value: open }] : []), maths(child, value), ...(close ? [{ type: 'text', value: close }] : [])];
  });
}

/** What stands apart in one formula, an equation and "ΔH = +206" beside it, is two. */
function apart(children: Child[]): Child[] {
  return children.flatMap((child) => {
    if (!isMath(child) || /\\(?:left|right|begin|end)(?![A-Za-z])/.test(child.value)) return [child];
    const pieces = child.value.split(/\s*(?:\\q?quad(?![A-Za-z])\s*)+/);
    const whole = (tex: string) => tex.split('{').length === tex.split('}').length;
    if (pieces.length < 2 || !pieces.every((p) => p.trim() && whole(p))) return [child];
    return pieces.flatMap((p, i) => (i ? [{ type: 'text', value: '\u2003' }, maths(child, p)] : [maths(child, p)]));
  });
}

/** One line's chemical equation, its formulae in maths with its signs. */
function equation(line: Child[]): Child[] {
  const formulae = line.filter(isMath);
  if (!formulae.some((m) => ARROW_RE.test(m.value)) || !formulae.some((m) => /[_^]/.test(m.value))) return line;
  const out: Child[] = [];
  for (let i = 0; i < line.length; i += 1) {
    const child = line[i];
    const next = line[i + 1];
    const last = out[out.length - 1];
    if (isMath(child) && isMath(last)) {
      out[out.length - 1] = maths(last, `${last.value} ${child.value}`);
      continue;
    }
    if (isText(child) && isMath(last) && ENDS_IN_SIGN_RE.test(last.value)) {
      const m = FORMULA_FIRST_RE.exec(child.value);
      if (m) {
        out[out.length - 1] = maths(last, `${last.value} ${asMath(m[1], m[2], m[3])}`);
        const rest = child.value.slice(m[0].length);
        if (rest.trim()) out.push({ ...child, value: rest });
        continue;
      }
    }
    if (isText(child) && isMath(next) && OPENS_WITH_SIGN_RE.test(next.value)) {
      const m = FORMULA_LAST_RE.exec(child.value);
      if (m) {
        const before = child.value.slice(0, m.index) + m[1];
        if (before.trim()) out.push({ ...child, value: before });
        out.push(maths(next, asMath(m[2], m[3], m[4])));
        continue;
      }
    }
    out.push(child);
  }
  return out;
}

/** A sign alone between words, as text. */
function signsAsText(line: Child[]): Child[] {
  const out: Child[] = [];
  line.forEach((child, i) => {
    const sign = isMath(child) ? SIGNS[child.value.trim()] : undefined;
    const before = line[i - 1];
    const after = line[i + 1];
    const words = (c: Child | undefined) => c === undefined || !isMath(c);
    const said = (isText(before) && /\S/.test(before.value)) || (isText(after) && /\S/.test(after.value));
    out.push(sign && words(before) && words(after) && said ? { type: 'text', value: sign } : child);
  });
  // (One text again: a line may end between two pieces of one.)
  return out.reduce<Child[]>((all, child) => {
    const last = all[all.length - 1];
    if (isText(child) && isText(last)) all[all.length - 1] = { ...last, value: last.value + child.value };
    else all.push(child);
    return all;
  }, []);
}

const UNITS = String.raw`(?:[kcmµn]?m|[kmµ]?g|m?l|litres?|[kMGm]?(?:J|W|N|V|A|Pa|Hz|eV)|mol|dm|cm³|min|°C|K|Ω|%|million|billion)`;
const UNIT_RE = new RegExp(String.raw`(\d) (?=${UNITS}(?![\p{L}\p{N}]))`, 'gu');
/** "O = 16", "£65 000", "25 cm": a value stays on one line, with what it is the value of. */
const valuesHeld = (text: string) =>
  text
    .replace(/(?<![\p{L}\p{N}])([A-Z][a-z]?|[a-z]) = (?=[\d−-]*\d)/gu, `$1${NO_BREAK_SPACE}=${NO_BREAK_SPACE}`)
    .replace(/(\d) (?=\d{3}(?!\d))/g, `$1${NO_BREAK_SPACE}`)
    .replace(UNIT_RE, `$1${NO_BREAK_SPACE}`);

const TALL_RE = /\\(?:frac|sum|int|prod|lim)(?![A-Za-z])/;
/** A formula with nothing beside it but a stop, at the size papers give it. */
function fullSize(line: Child[]): Child[] {
  const printed = line.filter((c) => c.type !== 'break' && !(isText(c) && !c.value.trim()));
  const [formula, stop] = printed;
  if (!isMath(formula) || printed.length > 2 || (stop && !(isText(stop) && /^\s*[.,;]\s*$/.test(stop.value)))) return line;
  if (!TALL_RE.test(formula.value) || /^\s*\\displaystyle/.test(formula.value)) return line;
  return line.map((c) => (c === formula ? maths(formula, `\\displaystyle ${formula.value}`) : c));
}

export function remarkOneType() {
  return (tree: Root) => {
    visit(tree, (node, _index, above) => {
      const parent = node as unknown as Child;
      const paragraph = parent.type === 'paragraph' && above?.type !== 'listItem';
      if (!Array.isArray(parent.children) || !parent.children.some((c) => isMath(c) || isText(c))) return;
      // (A degree sign some papers set as a raised letter o.)
      parent.children = parent.children.map((c) => (isMath(c) && c.value.search(RAISED_O_RE) >= 0 ? maths(c, c.value.replace(RAISED_O_RE, '^{\\circ}')) : c));
      const lines: Child[][] = [[]];
      for (const child of bracketsOutside(parent.children)) {
        if (child.type === 'break') lines.push([child], []);
        else lines[lines.length - 1].push(child);
      }
      parent.children = lines.flatMap((line) => signsAsText(apart(paragraph ? fullSize(equation(line)) : equation(line))));
      parent.children.forEach((child, i) => {
        if (!isText(child)) return;
        child.value = valuesHeld(child.value);
        // (What an equation is of stays with it: "MgO = 40.3".)
        const next = parent.children?.[i + 1];
        if (isMath(next) && /^\s*(?:=|\\approx)/.test(next.value)) child.value = child.value.replace(/(\S) $/, `$1${NO_BREAK_SPACE}`);
      });
    });
  };
}
