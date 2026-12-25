/**
 * Draws a table heading over the columns it covers.
 *
 * The import writes a cell that reaches over the next one with nothing at all
 * between their bars ("| data ||||", MultiMarkdown's spelling), where a cell
 * that is only empty has a space. GFM reads both as empty cells: the ones
 * without a space are taken out and counted into the cell before them.
 */
import type { Root, TableCell } from 'mdast';
import { visit } from 'unist-util-visit';

/** For each cell of a row as it is written, whether it reaches over from the one before. */
export function coveredCells(row: string): boolean[] {
  const cells = row.trim().replace(/^\|/, '').replace(/(?<!\\)\|$/, '').split(/(?<!\\)\|/);
  return cells.map((cell, i) => i > 0 && cell === '');
}

export function remarkTableSpans() {
  return (tree: Root, file: { value?: unknown }) => {
    const source = String(file.value ?? '');
    visit(tree, 'table', (table) => {
      for (const row of table.children) {
        const [from, to] = [row.position?.start.offset, row.position?.end.offset];
        const text = from === undefined || to === undefined ? '' : source.slice(from, to);
        const covered = text.includes('||') ? coveredCells(text) : [];
        if (covered.length !== row.children.length) continue;
        const kept: { cell: TableCell; span: number }[] = [];
        row.children.forEach((cell, i) => {
          if (covered[i] && kept.length && cell.children.length === 0) kept[kept.length - 1].span += 1;
          else kept.push({ cell, span: 1 });
        });
        if (kept.length === row.children.length) continue;
        for (const { cell, span } of kept) {
          if (span > 1) cell.data = { ...cell.data, hProperties: { ...cell.data?.hProperties, colSpan: span } };
        }
        row.children = kept.map(({ cell }) => cell);
        // (With alignments given, a row is filled up to their number again.)
        table.align = null;
      }
    });
  };
}
