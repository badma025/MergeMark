/**
 * Keeps a line of verse or drama that is wider than the card in its place.
 *
 * The import sets a line in with wide spaces ("OLD MAN  Threescore and ten I
 * can remember well;", and under it "  Within the volume of which time …").
 * What did not fit used to go on at the card's edge, where the speakers' names
 * stand. It goes on a little further in than its line begins, as printed plays
 * and poems have it.
 */
import type { Root } from 'mdast';
import { visit } from 'unist-util-visit';

type Child = { type: string; value?: string; data?: Record<string, unknown>; children?: Child[] };

const SET_IN_RE = /^\u2003+/;
/** A name and the room after it. */
const SPEAKER_RE = /^[^\u2003]{0,28}\u2003{2,}(?=\S)/;

/** What a line opens with, whatever its type. */
function said(line: Child[]): string {
  const text = (c: Child): string => c.value ?? (c.children ?? []).map(text).join('');
  return line.filter((c) => c.type !== 'lineNumber').map(text).join('');
}

function hanging(line: Child[], from: number, to: number): Child {
  return { type: 'verseLine', data: { hName: 'span', hProperties: { className: ['block'], style: `padding-left:${to}em;text-indent:${from - to}em` } }, children: line };
}

export function remarkVerse() {
  return (tree: Root) => {
    visit(tree, 'paragraph', (node) => {
      const parent = node as unknown as { children: Child[] };
      const lines: Child[][] = [[]];
      for (const child of parent.children) {
        if (child.type === 'break') lines.push([]);
        else lines[lines.length - 1].push(child);
      }
      const verse = lines.filter((line) => SET_IN_RE.test(said(line))).length;
      if (!verse) return;
      const out: Child[] = [];
      let block = true;
      for (const line of lines) {
        const words = said(line);
        const room = SET_IN_RE.exec(words)?.[0].length ?? 0;
        // (A counted line has its number first, which stands in the margin.)
        const at = line.findIndex((c) => c.type !== 'lineNumber');
        const first = line[at];
        const kept = !room && !SPEAKER_RE.test(words);
        if (kept) {
          if (!block) out.push({ type: 'break' });
          out.push(...line);
        } else if (room && first?.type === 'text') {
          const opening = { ...first, value: (first.value ?? '').replace(SET_IN_RE, '') };
          out.push(hanging([...line.slice(0, at), opening, ...line.slice(at + 1)], room, room + 1));
        } else {
          out.push(hanging(line, 0, room ? room + 1 : 3));
        }
        block = !kept;
      }
      parent.children = out;
    });
  };
}
