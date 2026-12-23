import { preprocessExamMarkdown } from './preprocess-math.ts';
import { showAnswerGaps } from './answer-gaps.ts';

/** "900 000" alone in a table cell stays on one line: its spaces become no-break spaces. */
const keepGroupedNumbers = (text: string) =>
  text.replace(/^\|.*\|$/gm, (row) => row.replace(/(?<=\| *[£$€]?)\d{1,3}(?: \d{3})+(?= *\|)/g, (n) => n.replace(/ /g, '\u00a0')));

/** A card's stored text as the app shows it: the one path from a card to the Markdown renderer. */
export function displayMarkdown(content: string | null | undefined): string {
  return keepGroupedNumbers(preprocessExamMarkdown(showAnswerGaps(content ?? '')));
}
