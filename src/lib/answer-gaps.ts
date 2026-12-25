import { protectCode } from './preprocess-exam-markdown.ts';

/**
 * Answer space on a card.
 *
 * A paper prints dots in two places: on lines for writing an answer, which a
 * card does not need, and in the question itself, where they are a gap to fill
 * in ("The ........ system is run on the firmware"). A line made of nothing but
 * answer space is left off the card. A gap that shares its line with anything
 * else stays, at one length.
 */

/** How a gap is shown, in text and in maths. */
export const GAP = '............';
export const MATHS_GAP = String.raw`\text{${GAP}}`;
/** A gap inside an index ("the mass number of Xe") is a small one. */
const SCRIPT_GAP = String.raw`\ldots`;
/** Dots in a row before they are a gap: an ellipsis has three, or four with its full stop. */
const GAP_DOTS = 6;

const DOT = String.raw`(?:\\_|\\[lc]?dots(?![A-Za-z])|[._…])`;
const RUN_RE = new RegExp(`${DOT}(?:[ \\t]*${DOT})*`, 'g');
const WEIGHT_RE = /\\_|\\[lc]?dots|[._…]/g;

const isGap = (run: string) => (run.match(WEIGHT_RE) ?? []).reduce((n, t) => n + (t === '…' || t.endsWith('dots') ? 3 : 1), 0) >= GAP_DOTS;

const MARK_TAG_RE = /\*{0,2}\[\s*\d+\s*(?:marks?)?\s*\]\*{0,2}/gi;
const UNIT = String.raw`(?:cm|mm|km|m|kg|mg|g|grams?|kilograms?|ml|l|litres?|s|secs?|seconds?|mins?|minutes?|h|hrs?|hours?|p|pence|degrees?|m\/s|km\/h|N|J|W|V|A|C|K|Pa|Hz|%|°)`;
const ONLY_UNITS_RE = new RegExp(`^(?:\\s*(?:${UNIT}(?:\\^?\\{?[-−]?[0-9]\\}?|[²³])?|[£$€%°]|[(),:;=/.]))*\\s*$`);

/** What a line says besides its gaps and mark tag, with maths markup taken off. */
function wording(line: string): string {
  return line
    .replace(RUN_RE, (run) => (isGap(run) ? ' ' : run))
    .replace(MARK_TAG_RE, ' ')
    .replace(/\\(?:text|mathrm|mathbf|mathit)\s*\{([^{}]*)\}/g, '$1')
    .replace(/\^\{?\\circ\}?/g, '°')
    .replace(/\\[ ,;!]|\\q?quad/g, ' ')
    .replace(/(?<!\\)\$|\\(?=[%$])|\*\*/g, ' ')
    .trim();
}

/** A line of a sentence whose gap has a printed line to itself. */
const continuesSentence = (prev: string, next: string) => /[a-zà-ÿ,]$/.test(prev) && /^[a-zà-ÿ]/.test(next);

/** Label of the box an OCR multiple-choice answer is written in. */
const ANSWER_LABEL_RE = /^(?:\*\*)?Your answer:?(?:\*\*)?$/;

export function showAnswerGaps(raw: string): string {
  if (!raw) return '';
  const { masked, restore } = protectCode(raw);
  const images: string[] = [];
  const lines = masked
    .replace(/!\[[^\]]*\]\([^)]*\)/g, (link) => `\u0004${images.push(link) - 1}\u0004`)
    .split('\n');
  const near = (i: number, step: number) => {
    for (let j = i + step; j >= 0 && j < lines.length; j += step) if (lines[j].trim()) return lines[j].trim();
    return '';
  };

  const out: string[] = [];
  for (const [i, line] of lines.entries()) {
    const gaps = (line.match(RUN_RE) ?? []).some(isGap);
    if (!gaps) {
      if (!ANSWER_LABEL_RE.test(line.trim())) out.push(line);
      continue;
    }
    const words = wording(line);
    // ("(b) ..........", "**07.2** ..........")
    const label = /^\((?:[a-z]|[ivx]+)\)$/.exec(words)?.[0] ?? /^\s*(\*\*\d{1,2}\.\d{1,2}\*\*)[\s.…_]*(?:\*\*\[|$)/.exec(line)?.[1];
    if (!/^\s*\|/.test(line) && (label || ANSWER_LABEL_RE.test(words) || ONLY_UNITS_RE.test(words)) && !continuesSentence(near(i, -1), near(i, 1))) {
      // An answer line: what is left of it is its part label and its mark
      const kept = [label, ...(line.match(MARK_TAG_RE) ?? [])].filter(Boolean).join(' ');
      if (kept) out.push(kept);
      continue;
    }
    let dollars = 0;
    let from = 0;
    out.push(
      line
        .replace(RUN_RE, (run, at: number) => {
          dollars += (line.slice(from, at).match(/(?<!\\)\$/g) ?? []).length;
          from = at;
          if (!isGap(run)) return run;
          const before = line.slice(0, at);
          // The stop of a finished sentence is its own. Dots that close the
          // line after it are where its answer goes: "Tienen varios tamaños. ....."
          const stop = dollars % 2 === 0 && /^\.\s/.test(run) && /[\p{L}\p{N})\]’”$]$/u.test(before) ? '.' : '';
          // (The number or letter of a list's entry ends no sentence: "Products: 1. ..... 2. .....")
          const entry = /(?:^|[\s(])(?:\d{1,2}|\p{L})$/u.test(before);
          if (stop && !entry && !line.slice(at + run.length).replace(MARK_TAG_RE, '').trim()) return stop;
          const spaced = (gap: string) => `${stop}${stop || /[\p{L}$=]$/u.test(before) ? ' ' : ''}${gap}${/^[\p{L}\p{N}]/u.test(line.slice(at + run.length)) ? ' ' : ''}`;
          return dollars % 2 ? (/[_^]\{\s*$/.test(before) ? SCRIPT_GAP : spaced(MATHS_GAP)) : spaced(GAP);
        })
        // Dots the import split between maths and text are one gap
        .replace(/(\\text\{\.{12}\})\s*\$[.…]{1,5}/g, '$1$'),
    );
  }
  return restore(out.join('\n').replace(/\u0004(\d+)\u0004/g, (_m, n: string) => images[Number(n)]));
}
