/**
 * Shows the numbers a source counts its lines with.
 *
 * The import writes "5 │ " before the words the source's fifth line opens
 * with, at the start of a line of verse and in the middle of a paragraph of
 * prose. The number is shown small and apart from the text, so that a
 * question about "lines 5 to 10" can be followed and the sentence still read.
 */
import type { Root } from 'mdast';
import { SKIP, visit } from 'unist-util-visit';

const SHOWN = 'mr-1 rounded bg-muted px-1 py-px align-[0.12em] text-[0.68em] leading-none tabular-nums text-muted-foreground';
const LINE_NUMBER_RE = /(^|\s)(\d{1,3}) │ ?/g;

export function remarkLineNumbers() {
  return (tree: Root) => {
    visit(tree, 'text', (node, index, parent) => {
      if (!parent || index === undefined || !node.value.includes('│')) return;
      const parts: unknown[] = [];
      let from = 0;
      for (const m of node.value.matchAll(LINE_NUMBER_RE)) {
        const before = node.value.slice(from, m.index) + m[1];
        if (before) parts.push({ type: 'text', value: before });
        parts.push({
          type: 'lineNumber',
          children: [{ type: 'text', value: m[2] }],
          data: { hName: 'span', hProperties: { className: SHOWN, title: `Line ${m[2]}` } },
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
