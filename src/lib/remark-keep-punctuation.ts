/**
 * Keeps punctuation on the line of what it belongs to.
 *
 * A browser may break a line on either side of a formula, so the full stop
 * after "4200 J kg⁻¹ K⁻¹" could start the next line, and "(" stay behind: a
 * formula and what touches it share a span that does not wrap. French sets a
 * space before "!", "?", ":", ";" and inside « », which is no place to end a
 * line either.
 */
import type { Parent, PhrasingContent, Root } from 'mdast';
import { SKIP, visit } from 'unist-util-visit';

const NO_BREAK_SPACE = '\u00a0';
/** Longer formulas need the breaks KaTeX leaves after their operators. */
const LONGEST_HELD = 32;

export function keepFrenchSpacing(text: string): string {
  return text
    .replace(/(?<=[\p{L}\p{N}»”)]) (?=[!?;:»](?:\s|$))/gu, NO_BREAK_SPACE)
    .replace(/« (?=\S)/g, `«${NO_BREAK_SPACE}`);
}

/** About how many characters a formula prints. */
function printedLength(tex: string): number {
  return tex.replace(/\\(?:mathrm|text|mathbf|mathit|left|right)\b/g, '').replace(/\\[A-Za-z]+/g, 'x').replace(/[{}^_\\\s]/g, '').length;
}

type Held = { type: 'held'; data: { hName: 'span'; hProperties: { className: string[] } }; children: PhrasingContent[] };

export function remarkKeepPunctuation() {
  return (tree: Root) => {
    visit(tree, 'text', (node) => {
      node.value = keepFrenchSpacing(node.value);
    });
    visit(tree, (node) => {
      const parent = node as unknown as Parent;
      if ((node as { type: string }).type === 'held') return SKIP;
      if (!Array.isArray(parent.children) || !parent.children.some((child) => (child as { type: string }).type === 'inlineMath')) return;
      const kept: unknown[] = [];
      const children = [...parent.children] as { type: string; value?: string }[];
      children.forEach((child, i) => {
        if (child.type !== 'inlineMath' || printedLength(child.value ?? '') > LONGEST_HELD) {
          kept.push(child);
          return;
        }
        const before = kept[kept.length - 1] as { type: string; value: string } | undefined;
        const after = children[i + 1];
        // (An option's tag and an allocation of marks stand apart.)
        const lead = before?.type === 'text' ? /[^\s\]]{1,12}$/.exec(before.value)?.[0] ?? '' : '';
        const tail = after?.type === 'text' ? /^[^\s[]{1,12}/.exec(after.value ?? '')?.[0] ?? '' : '';
        if (!lead && !tail) {
          kept.push(child);
          return;
        }
        if (lead && before) {
          kept[kept.length - 1] = { ...before, value: before.value.slice(0, -lead.length) };
        }
        if (tail) {
          children[i + 1] = { ...after, value: (after.value ?? '').slice(tail.length) };
        }
        const held: Held = {
          type: 'held',
          data: { hName: 'span', hProperties: { className: ['whitespace-nowrap'] } },
          children: [...(lead ? [{ type: 'text', value: lead }] : []), child, ...(tail ? [{ type: 'text', value: tail }] : [])] as PhrasingContent[],
        };
        kept.push(held);
      });
      parent.children = kept.filter((child) => (child as { type: string }).type !== 'text' || (child as { value: string }).value !== '') as Parent['children'];
    });
  };
}
