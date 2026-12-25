/**
 * Shows the numbers a source counts its lines with.
 *
 * The import writes "5 │ " before the words the source's fifth line opens
 * with, at the start of a line of verse and in the middle of a paragraph of
 * prose. The number is shown small and apart from the text, so that a
 * question about "lines 5 to 10" can be followed and the sentence still read.
 *
 * Verse and drama keep the lines the paper prints, and there the number stands
 * at the right-hand edge, as in the paper's margin: before the words it would
 * push the counted line out of its column.
 */
import type { Root } from 'mdast';
import { SKIP, visit } from 'unist-util-visit';

const CHIP = 'rounded bg-muted px-1 py-px text-[0.68em] leading-none tabular-nums text-muted-foreground';
const IN_TEXT = `mr-1 align-[0.12em] ${CHIP}`;
/** (A line set in hands its indent on to what floats in it.) */
const IN_MARGIN = `float-right ml-2 mt-[0.5em] indent-0 ${CHIP}`;
const LINE_NUMBER_RE = /(^|\s)(\d{1,3}) │ ?/g;
/** The letters of a printed line, at the most: a longer one is a paragraph. */
const PRINTED_LINE = 110;

type Child = { type: string; value?: string; children?: Child[]; data?: Record<string, unknown> };

const said = (c: Child): string => c.value ?? (c.children ?? []).map(said).join('');

/** Whether a paragraph stands in the paper's own lines, most of those counted. */
function keepsItsLines(children: Child[]): boolean {
  const lines: string[] = [''];
  for (const child of children) {
    if (child.type === 'break') lines.push('');
    else lines[lines.length - 1] += said(child);
  }
  const counted = lines.filter((line) => line.includes(' │ '));
  const printed = counted.filter((line) => line.length <= PRINTED_LINE && /^\d{1,3} │ [^│]*$/.test(line));
  return lines.length > 1 && 2 * printed.length > counted.length;
}

export function remarkLineNumbers() {
  return (tree: Root) => {
    const inMargin = new Set<unknown>();
    visit(tree, 'paragraph', (node) => {
      if (keepsItsLines(node.children as Child[])) inMargin.add(node);
    });
    visit(tree, 'text', (node, index, parent) => {
      if (!parent || index === undefined || !node.value.includes('│')) return;
      const before = parent.children[index - 1];
      const opensLine = !before || before.type === 'break';
      const parts: unknown[] = [];
      let from = 0;
      for (const m of node.value.matchAll(LINE_NUMBER_RE)) {
        const words = node.value.slice(from, m.index) + m[1];
        if (words) parts.push({ type: 'text', value: words });
        const margin = inMargin.has(parent) && opensLine && m.index === 0;
        parts.push({
          type: 'lineNumber',
          children: [{ type: 'text', value: m[2] }],
          data: { hName: 'span', hProperties: { className: margin ? IN_MARGIN : IN_TEXT, title: `Line ${m[2]}` } },
        });
        from = m.index + m[0].length;
      }
      if (from === 0) return;
      if (from < node.value.length) parts.push({ type: 'text', value: node.value.slice(from) });
      parent.children.splice(index, 1, ...(parts as typeof parent.children));
      return [SKIP, index + parts.length];
    });
  };
}
