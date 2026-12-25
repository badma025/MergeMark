/**
 * Option lists
 *
 * Finds the answer options of a card (A, B, C, … each on its own line, or all
 * on one) and sets them as Markdown list items tagged `[MCQ:X]`, which the
 * renderer draws as option boxes.
 *
 * Parts of a question ("(a) Find the value of...", "(b) Show that...") are
 * never options: only capital letters in order are, and a part ends a list.
 */

const SUBQUESTION_VERB_REGEX = /^(?:find|show|prove|calculate|determine|evaluate|state|hence|given|verify|describe|explain|sketch|differentiate|integrate|solve|write|express|suggest|estimate|deduce)\b/i;

/**
 * Checks if a string or link target is an image URL/file
 */
function isImageTarget(url: string): boolean {
  const trimmed = url.trim();
  return (
    /\.(?:png|jpe?g|webp|svg|gif|bmp|tiff?)(?:\?.*)?$/i.test(trimmed) ||
    trimmed.startsWith('data:image/') ||
    trimmed.startsWith('appdata://') ||
    trimmed.startsWith('asset://') ||
    trimmed.startsWith('/') ||
    /^[a-zA-Z]:[\\/]/.test(trimmed)
  );
}

/**
 * Moves the question's own pictures above its options, where an older import
 * put them at the end of the card. Only pictures straight after the last list,
 * with nothing but its mark below them: one with text around it is where the
 * paper prints it, and may belong to a later part.
 */
export function promoteDiagramsAboveMcq(markdown: string): string {
  if (!markdown?.includes('[MCQ:')) return markdown;
  const lines = markdown.split('\n');
  const isOption = (l: string) => TAGGED_OPTION_RE.test(l);
  let end = lines.length - 1;
  while (end >= 0 && !isOption(lines[end])) end -= 1;
  let start = end;
  while (start > 0 && (isOption(lines[start - 1]) || (!lines[start - 1].trim() && start > 1 && isOption(lines[start - 2])))) start -= 1;
  const after = lines.slice(end + 1);
  const pictures = after.filter((l) => PICTURE_RE.test(l.trim()));
  if (!pictures.length || TAGGED_OPTION_RE.exec(lines[end])?.[2] === '') return markdown;
  if (pictures.some((l) => OPTION_PICTURE_RE.test(l.trim())) || after.some((l) => l.trim() && !PICTURE_RE.test(l.trim()) && !MARK_LINE_RE.test(l.trim()))) return markdown;
  const rest = after.filter((l) => !PICTURE_RE.test(l.trim())).join('\n').trim();
  return [
    lines.slice(0, start).join('\n').trimEnd(),
    pictures.map((l) => l.trim()).join('\n\n'),
    lines.slice(start, end + 1).join('\n'),
    rest,
  ].filter(Boolean).join('\n\n') + '\n';
}

/**
 * Detects questions ending with 3 to 5 standalone diagrams (representing MCQ visual options)
 * and automatically structures them into standardized MCQ options, respecting any explicit
 * letter labels (e.g. "B", "Option B", alt="Option B", or filename "_b.png").
 */
export function convertStandaloneImagesToMcq(text: string): string {
  if (!text) return '';
  // If already has explicit MCQ tags, leave untouched
  if (text.includes('[MCQ:')) return text;
  // Pictures at the end of a question of several parts, or of one that asks for
  // nothing to be picked, are its figures
  if (/^(?:\([a-z]\)|\*\*\d{1,2}\.\d{1,2}\*\*)/m.test(text) || !/\b(?:which|what|select|choose|identify|tick|circle|one of)\b/i.test(text)) return text;

  const lines = text.split('\n');
  const LETTERS = ['A', 'B', 'C', 'D', 'E'];

  // Scan trailing lines for standalone images and optional preceding letter labels
  const detectedOptions: Array<{
    letter: string | null;
    imageLine: string;
    lineIndices: number[];
  }> = [];

  let idx = lines.length - 1;
  while (idx >= 0) {
    const line = lines[idx].trim();
    if (line === '') {
      idx--;
      continue;
    }

    const imgMatch = line.match(/^!\[([^\]]*)\]\(([^)]+)\)$/);
    if (!imgMatch) {
      break;
    }

    const altText = imgMatch[1];
    const url = imgMatch[2];
    const lineIndices = [idx];

    // Check if the preceding line is an explicit letter label (e.g. "A", "Option A", "**A**", "(A)")
    let explicitLetter: string | null = null;
    let prevIdx = idx - 1;
    while (prevIdx >= 0 && lines[prevIdx].trim() === '') {
      prevIdx--;
    }

    if (prevIdx >= 0) {
      const prevLine = lines[prevIdx].trim();
      const labelMatch = prevLine.match(/^(?:Option\s+|Choice\s+)?(?:\*\*|\[|\()?\s*([A-E])\s*(?:\*\*|\]|\)|\.|:)?$/i);
      if (labelMatch) {
        explicitLetter = labelMatch[1].toUpperCase();
        lineIndices.push(prevIdx);
        idx = prevIdx; // consume label line
      }
    }

    // Check alt text if no preceding label
    if (!explicitLetter && altText) {
      const altLetterMatch = altText.match(/\b(?:Option|Choice|Diagram)?\s*([A-E])\b/i);
      if (altLetterMatch) {
        explicitLetter = altLetterMatch[1].toUpperCase();
      }
    }

    // Check URL / filename if still no letter
    if (!explicitLetter && url) {
      const urlMatch = url.match(/[_\-/]([a-eA-E])\.(?:png|jpe?g|webp|svg|gif)\b/i);
      if (urlMatch) {
        explicitLetter = urlMatch[1].toUpperCase();
      }
    }

    detectedOptions.unshift({
      letter: explicitLetter,
      imageLine: line,
      lineIndices,
    });

    idx--;
  }

  // If there are 3 to 5 trailing standalone images, convert them to MCQ options
  if (detectedOptions.length >= 3 && detectedOptions.length <= 5) {
    // Find the earliest line index consumed
    const allIndices = detectedOptions.flatMap(o => o.lineIndices);
    const minIndex = Math.min(...allIndices);
    const stem = lines.slice(0, minIndex).join('\n').trimEnd();

    // Assign letters: if any option didn't have an explicit letter, fill from unused LETTERS
    const usedLetters = new Set(detectedOptions.map(o => o.letter).filter((l): l is string => l !== null));
    const availableLetters = LETTERS.filter(l => !usedLetters.has(l));

    const resolved = detectedOptions.map(opt => {
      let letter = opt.letter;
      if (!letter) {
        letter = availableLetters.shift() || 'A';
      }
      const match = opt.imageLine.match(/^!\[([^\]]*)\]\(([^)]+)\)$/);
      if (match) {
        const url = match[2];
        return {
          letter,
          formatted: `- [MCQ:${letter}] ![Option ${letter}](${url})`
        };
      }
      return {
        letter,
        formatted: `- [MCQ:${letter}] ${opt.imageLine}`
      };
    });

    // Sort alphabetically by letter so A is first, B is second, C is third, D is fourth
    resolved.sort((a, b) => a.letter.localeCompare(b.letter));

    return `${stem}\n\n${resolved.map(r => r.formatted).join('\n')}\n`;
  }

  return text;
}

/**
 * Formats bare LaTeX math or units inside an MCQ option body into clean $ ... $ math
 */
export function formatMcqOptionBody(rawBody: string): string {
  let body = rawBody.trim();

  if (body.includes('$')) {
    return body.replace(/\${3,}/g, '$');
  }
  // Markdown payloads and prose are never standalone equations.
  if (body.includes('](') || body.split(/\s+/).length > 3) return body;

  const hasLatex = /(?:\\(?:times|frac|dfrac|cfrac|sqrt|pm|mp|approx|leq|geq|cdot|text|mu|pi|alpha|beta|gamma|delta|Delta|Omega|theta|lambda|sigma|varepsilon|mathrm|mathbf|vmatrix|pmatrix)|10\^\{?[-−–\d]+\}?|\^\{?[-−–\d]+\}?|_[0-9a-zA-Z]+|\b\d+(?:\.\d+)?\s*[×x]\s*10)/i.test(body);

  if (hasLatex) {
    const unitMatch = body.match(/^(.*?)[ \t]+([A-Za-z]+|\\[a-zA-Z]+(?:\{[^\}]*\})?)$/);
    if (unitMatch && !body.endsWith('}')) {
      const mathPart = unitMatch[1].trim();
      const unitPart = unitMatch[2].trim();
      if (unitPart.startsWith('\\')) {
        body = `$${mathPart}\\ ${unitPart}$`;
      } else {
        body = `$${mathPart}\\text{ ${unitPart}}$`;
      }
    } else {
      body = `$${body}$`;
    }
  }

  return body;
}

/**
 * An option list: options A, B, C … in order, each starting its own line. The
 * import tags the four options of a multiple-choice question ("- [MCQ:A] …");
 * a longer list, or one inside a question of several parts, it leaves as
 * printed ("A Australia"). A card can hold several lists, one for each part.
 */
interface OptionLine {
  letter: string;
  body: string;
  tagged: boolean;
}

const TAGGED_OPTION_RE = /^[ \t]*-[ \t]+\[MCQ:([A-Z])\][ \t]*(.*)$/;
const PRINTED_OPTION_RE = /^[ \t]*(?:[-*+][ \t]+)?(?:\*\*|\[)?\s*([A-Z])(?:[\s.:)\]]+|\*\*[\s.:)\]]*|$)(.*)$/;
const PICTURE_RE = /^!\[/;
const OPTION_PICTURE_RE = /^!\[(?:Option|Choice)\s+[A-Z]\]/i;
/** "(b)", "*(b)", and AQA's "**07.2**". */
const PART_LABEL_RE = /^(?:(?:\\?\*)?\((?:[a-z]|[ivx]+)\)|\*\*\d{1,2}\.\d{1,2}\*\*)(?:\s|$)/;
const MARK_LINE_RE = /^(?:\*\*)?[[(]\s*(?:Total\b[^\])]*|\d+\s*marks?|\d+)\s*[\])](?:\*\*)?$/i;
const TRAILING_MARK_RE = /\s*(\*\*\[\s*(\d+)\s*marks?\s*\]\*\*|\[\s*(\d+)\s*marks?\s*\])\s*$/i;
/** Lines after an option before its list is taken to have ended without it. */
const MAX_OPTION_LINES = 8;

function optionLine(line: string): OptionLine | null {
  const tagged = TAGGED_OPTION_RE.exec(line);
  if (tagged) return { letter: tagged[1], body: tagged[2].trim(), tagged: true };
  const printed = PRINTED_OPTION_RE.exec(line);
  return printed ? { letter: printed[1], body: printed[2].replace(/^\*\*/, '').trim(), tagged: false } : null;
}

/** A line no option runs on into: a part, a mark, a table, a heading. */
const endsList = (line: string) => PART_LABEL_RE.test(line) || MARK_LINE_RE.test(line) || /^(?:\||#|\*\*\[)/.test(line);
const endsSentence = (line: string) => /[.?!…](?:["'’”)]|\$)*$/.test(line);

/** Options printed across one line: "A Lucía B Hugo C Elena D Alejandro". */
function optionsOnOneLine(line: string): string[] | null {
  const m = /^\s*A[.:)]?\s+(\S.*?)\s+B[.:)]?\s+(\S.*?)\s+C[.:)]?\s+(\S.*?)\s+D[.:)]?\s+(\S.*?)\s*$/.exec(line);
  if (!m) return null;
  const bodies = m.slice(1, 5);
  // "A line through B and C meets D again at E" is a sentence
  if (bodies.slice(0, 3).some((b) => /(?:^|\s)(?:and|or|at|to|from|of|is|are|points?|line|through|between|with|by|that)$|,$/i.test(b)) || endsSentence(bodies[3])) return null;
  return bodies;
}

interface OptionList {
  options: Array<{ letter: string; body: string }>;
  /** The list's first line: A, or A's picture above it */
  start: number;
  /** Pictures printed among the options that belong to the question, not to one of them */
  stemPictures: string[];
  /** First line after the list */
  end: number;
}

/** The nearest line above `i` with something on it, or -1. */
function lineBefore(lines: string[], i: number): number {
  let j = i - 1;
  while (j >= 0 && !lines[j].trim()) j -= 1;
  return j;
}

/** Reads the option list whose A is on line `start`, or null when there is none. */
function readOptionList(lines: string[], start: number): OptionList | null {
  const first = optionLine(lines[start]);
  if (!first || first.letter !== 'A') return null;
  const options: Array<{ letter: string; body: string; more: Array<{ text: string; line: number }>; line: number }> = [{ letter: 'A', body: first.body, more: [], line: start }];
  const stemPictures: string[] = [];
  let pictures: string[] = [];
  let tagged = first.tagged;

  for (let i = start + 1; i < lines.length; i += 1) {
    const text = lines[i].trim();
    if (!text) continue;
    const current = options[options.length - 1];
    const option = optionLine(lines[i]);
    if (option && option.letter.charCodeAt(0) === current.letter.charCodeAt(0) + 1 && (!tagged || option.tagged)) {
      stemPictures.push(...pictures);
      pictures = [];
      tagged ||= option.tagged;
      options.push({ letter: option.letter, body: option.body, more: [], line: i });
      continue;
    }
    if (option?.letter === 'A' || endsList(text)) break;
    if (PICTURE_RE.test(text) && (current.body || current.more.length) && !OPTION_PICTURE_RE.test(text)) {
      pictures.push(text);
      continue;
    }
    current.more.push({ text, line: i });
    if (current.more.length > MAX_OPTION_LINES) break;
  }

  // Where the last option ends. The others show how an option runs on here: by
  // a line each (a value and its unit), or not at all. Otherwise a line goes on
  // with the option when the sentence does.
  const last = options[options.length - 1];
  const shared = options.length > 1 ? Math.min(...options.slice(0, -1).map((o) => o.more.length)) : 0;
  let kept = 0;
  let previous = { text: last.body, line: last.line };
  for (const more of last.more) {
    const follows = more.line === previous.line + 1 || (!previous.text && kept === 0);
    const runsOn = !previous.text || kept < shared || (!endsSentence(previous.text) && /^(?:[\p{Ll}(]|\$|\d)/u.test(more.text));
    if (!follows || !runsOn) break;
    kept += 1;
    previous = more;
  }
  last.more.length = kept;

  const read = options.map((o) => ({ letter: o.letter, body: [o.body, ...o.more.map((m) => m.text)].filter(Boolean).join(' ') }));
  const list: OptionList = { options: read, stemPictures, start, end: previous.line + 1 };
  // Pictures with their letters printed below them: each letter stands after its
  // own picture, the first of them before "A" and nothing after the last letter
  const above = lineBefore(lines, start);
  const isPicture = (s: string) => PICTURE_RE.test(s) && !/\)\s*\S/.test(s);
  if (above >= 0 && isPicture(lines[above].trim()) && !read[read.length - 1].body && read.slice(0, -1).every((o) => isPicture(o.body))) {
    const pictures = [lines[above].trim(), ...read.slice(0, -1).map((o) => o.body)];
    return { ...list, options: read.map((o, n) => ({ letter: o.letter, body: pictures[n] })), start: above };
  }
  if (tagged) return list;
  if (read.length < 3) return null;
  const bodies = read.map((o) => o.body);
  // Letters on lines of their own: options only when each has the same after it,
  // a picture or as many lines. Otherwise they label the rows of a chart, a
  // drawing or a match-up, or stand beside the middle of what they letter.
  if (options.some((o) => !o.body) && !bodies.every(isPicture)) {
    if (options.some((o) => o.body || o.more.length !== options[0].more.length) || !bodies[0]) return null;
  }
  // Rows of figures for one another ("A B: 5; C: 8")
  if (bodies.filter((b) => /^[A-Z]\s*[:=]\s*\d/.test(b)).length > 1) return null;
  // Parts of a question lettered in capitals
  if (SUBQUESTION_VERB_REGEX.test(bodies[0]) && bodies.filter((b) => SUBQUESTION_VERB_REGEX.test(b)).length > 1) return null;
  return list;
}

/** Sets every option list of a card as tagged list items, on lines of their own. */
export function structureOptionLists(text: string): string {
  const lines = text.split('\n');
  const out: string[] = [];
  const blank = () => {
    if (out.length && out[out.length - 1].trim()) out.push('');
  };
  for (let i = 0; i < lines.length; ) {
    const row = optionsOnOneLine(lines[i]);
    const list = row ? { options: row.map((body, n) => ({ letter: 'ABCD'[n], body })), stemPictures: [], start: i, end: i + 1 } : readOptionList(lines, i);
    if (!list) {
      out.push(lines[i]);
      i += 1;
      continue;
    }
    for (let taken = i - list.start; taken > 0; taken -= 1) out.pop();
    // A mark at the end of the last option is the question's
    const last = list.options[list.options.length - 1];
    const mark = TRAILING_MARK_RE.exec(last.body);
    if (mark) last.body = last.body.slice(0, mark.index);
    if (list.stemPictures.length) {
      blank();
      out.push(...list.stemPictures);
    }
    blank();
    for (const o of list.options) out.push(`- [MCQ:${o.letter}] ${formatMcqOptionBody(o.body)}`.trimEnd());
    out.push('');
    if (mark) out.push(`**[${mark[2] ?? mark[3]} mark${(mark[2] ?? mark[3]) === '1' ? '' : 's'}]**`, '');
    i = list.end;
    // One blank line already follows
    while (i < lines.length && !lines[i].trim()) i += 1;
  }
  return out.join('\n');
}

export function normalizeMCQOptions(markdown: string): string {
  if (!markdown) return '';
  let text = structureOptionLists(markdown.replace(/\r/g, ''));

  // Options printed as pictures alone
  text = convertStandaloneImagesToMcq(text);

  // A picture linked from an option is that option's picture:
  // "- [MCQ:A] [Option A](img.png)" -> "- [MCQ:A] ![Option A](img.png)"
  text = text.replace(
    /(^[ \t]*-[ \t]+\[MCQ:[A-Z]\][ \t]+)\[([^\]]*)\]\(([^)]+)\)/gm,
    (link, prefix, alt, url) => (isImageTarget(url) || /option|diagram|figure/i.test(alt) ? `${prefix}![${alt}](${url})` : link)
  );

  // Delimiters are local to an option, including malformed display markers
  text = text.replace(/^[ \t]*-[ \t]+\[MCQ:([A-Z])\][ \t]+(.+)$/gm, (_match, letter, rawBody) => {
    let body = rawBody.replace(/(?<!\\)\${2,}/g, '$');
    if ((body.match(/(?<!\\)\$/g) || []).length % 2) body += '$';
    return `- [MCQ:${letter}] ${body}`;
  });

  // Margin text an older import left at the start of a question
  text = text.replace(/^(?:box[ \t]+(?:0\s*)?\d+(?:[ \t]*\d+)?(?:[ \t]*\.[ \t]*\d+)?[ \t]*|box[ \t]+)(?=[A-Z])/, '');

  return promoteDiagramsAboveMcq(text);
}
