/**
 * A card's topics and the topics MergeMark suggests for it: what the library
 * keeps (JSON lists of names, src-tauri/src/topic_suggestions.rs) and how
 * the screens say it.
 */

/** A card's topics and suggestions as the library keeps them: JSON lists of names. */
export interface CardTopics {
  topics: string;
  suggestedTopics: string;
}

/** A topic suggested for a question being written (`SuggestedTopic`). */
export interface SuggestedTopic {
  name: string;
  probability: number;
}

/** What "Suggest topics for untagged cards" did (`UntaggedSummary`). */
export interface UntaggedSummary {
  cards: number;
  assigned: number;
  suggested: number;
  subjectsWithoutTopics: string[];
}

/** The names in a JSON list of topics; none when it is missing or not a list. */
export function topicNames(json: string | null | undefined): string[] {
  if (!json) return [];
  try {
    const value: unknown = JSON.parse(json);
    return Array.isArray(value) ? value.filter((t): t is string => typeof t === "string") : [];
  } catch {
    return [];
  }
}

/**
 * The topics the editor offers a card, each once: its suggestions first
 * (those its subject still lists), then its own topics that the list does
 * not name (so they can be taken off), then the subject's list.
 */
export function pickerTopics(listed: string[], suggested: string[], own: string[]): string[] {
  const names = new Set(listed);
  return [...new Set([...suggested.filter((t) => names.has(t)), ...own.filter((t) => !names.has(t)), ...listed])];
}

/**
 * The suggestions a card shows: those its subject still lists (a topic since
 * renamed or deleted is not offered).
 */
export function liveSuggestions(suggested: string[], modules: Record<string, string[]> | undefined): string[] {
  const listed = new Set(Object.values(modules ?? {}).flat());
  return suggested.filter((t) => listed.has(t));
}

/**
 * Why a card matches a topic filter: one of its topics is chosen ("tagged"),
 * or, when suggestions count, one of its suggestions is ("suggested").
 */
export function topicMatch(own: string[], suggested: string[], chosen: string[], includeSuggested: boolean): "tagged" | "suggested" | null {
  if (own.some((t) => chosen.includes(t))) return "tagged";
  if (includeSuggested && suggested.some((t) => chosen.includes(t))) return "suggested";
  return null;
}

/** The cards that suggest `topic` and do not have it: those a bulk accept tags. */
export function cardsToTag(cards: { id: string; topics: string[]; suggested: string[] }[], topic: string): string[] {
  return cards.filter((c) => c.suggested.includes(topic) && !c.topics.includes(topic)).map((c) => c.id);
}

/** Whether any module of a subject (its topic names by module) lists a topic. */
export function subjectHasTopics(modules: Record<string, string[]> | undefined): boolean {
  return Object.values(modules ?? {}).some((topics) => topics.length > 0);
}

const cards = (n: number) => (n === 1 ? "1 card" : `${n} cards`);

/** What topics an import's cards got, from the given counts, as one sentence. */
function given(assigned: number, suggested: number): string | null {
  if (assigned > 0 && suggested > 0) return `${cards(assigned)} given a topic, ${suggested} given suggestions.`;
  if (assigned > 0) return `${cards(assigned)} given a topic.`;
  if (suggested > 0) return `${cards(suggested)} given suggestions.`;
  return null;
}

/** The import log's line on topics: what the cards got, or why they got none. */
export function importTopicsLine(report: { topicsAssigned?: number; topicsSuggested?: number; topicsNote?: string | null }): string | null {
  if (report.topicsNote) return report.topicsNote;
  const line = given(report.topicsAssigned ?? 0, report.topicsSuggested ?? 0);
  return line ? `Topics: ${line}` : null;
}

/** What suggesting topics for the library's untagged cards did. */
export function untaggedMessage(summary: UntaggedSummary): string {
  if (summary.cards === 0) return "Every card already has topics.";
  const parts: string[] = [];
  const line = given(summary.assigned, summary.suggested);
  if (line) parts.push(line);
  const missing = summary.subjectsWithoutTopics;
  if (missing.length > 0) {
    const names = missing.length === 1 ? missing[0] : `${missing.slice(0, -1).join(", ")} and ${missing[missing.length - 1]}`;
    parts.push(`${names} ${missing.length === 1 ? "has" : "have"} no topics yet: add some in Curriculum Taxonomy, then run this again.`);
  }
  return parts.join(" ");
}
