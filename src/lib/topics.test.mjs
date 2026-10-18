import assert from 'node:assert/strict';
import test from 'node:test';
import { topicNames, pickerTopics, subjectHasTopics, liveSuggestions, topicMatch, cardsToTag, importTopicsLine, untaggedMessage } from './topics.ts';

test('a card keeps its topics as a JSON list of names', () => {
  assert.deepEqual(topicNames('["Moments","Forces"]'), ['Moments', 'Forces']);
  assert.deepEqual(topicNames('[]'), []);
  assert.deepEqual(topicNames(null), []);
  assert.deepEqual(topicNames(undefined), []);
  assert.deepEqual(topicNames(''), []);
  assert.deepEqual(topicNames('not json'), [], 'an unreadable list is no topics, not an error');
  assert.deepEqual(topicNames('{"a":1}'), []);
  assert.deepEqual(topicNames('["Moments",3,null]'), ['Moments']);
});

test("the editor's picker shows the card's suggestions first, then its own topics, then the list", () => {
  const listed = ['Algebra', 'Forces', 'Moments', 'Vectors'];
  assert.deepEqual(pickerTopics(listed, ['Moments', 'Vectors'], []), ['Moments', 'Vectors', 'Algebra', 'Forces']);
  // A topic the card has that the list no longer names can still be taken off.
  assert.deepEqual(pickerTopics(listed, ['Moments'], ['Needs Review', 'Forces']), ['Moments', 'Needs Review', 'Algebra', 'Forces', 'Vectors']);
  // A suggestion whose topic has since left the list is not offered.
  assert.deepEqual(pickerTopics(listed, ['Gone'], []), listed);
  assert.deepEqual(pickerTopics([], [], []), []);
});

test('a subject has topics when any of its modules lists one', () => {
  assert.equal(subjectHasTopics({ Mechanics: ['Moments'], Statistics: [] }), true);
  assert.equal(subjectHasTopics({ Mechanics: [], Statistics: [] }), false);
  assert.equal(subjectHasTopics({}), false);
  assert.equal(subjectHasTopics(undefined), false);
});

test('a card shows only the suggestions its subject still lists', () => {
  const modules = { Mechanics: ['Moments', 'Forces'], Statistics: ['Probability'] };
  assert.deepEqual(liveSuggestions(['Moments', 'Renamed away', 'Probability'], modules), ['Moments', 'Probability']);
  assert.deepEqual(liveSuggestions(['Moments'], {}), [], 'a subject with no topics has nothing to suggest');
  assert.deepEqual(liveSuggestions(['Moments'], undefined), []);
});

test('a topic filter matches a card by its topics, and by its suggestions when asked', () => {
  assert.equal(topicMatch(['Moments'], [], ['Moments', 'Forces'], false), 'tagged');
  assert.equal(topicMatch([], ['Moments'], ['Moments'], false), null, 'suggestions count only when asked');
  assert.equal(topicMatch([], ['Moments'], ['Moments'], true), 'suggested');
  assert.equal(topicMatch(['Moments'], ['Moments'], ['Moments'], true), 'tagged', 'a tag outranks a suggestion');
  assert.equal(topicMatch(['Forces'], ['Vectors'], ['Moments'], true), null);
});

test('the cards a topic can be given in bulk are those that suggest it and lack it', () => {
  const cards = [
    { id: 'a', topics: [], suggested: ['Moments', 'Forces'] },
    { id: 'b', topics: ['Moments'], suggested: ['Moments'] },
    { id: 'c', topics: ['Forces'], suggested: ['Moments'] },
    { id: 'd', topics: [], suggested: ['Forces'] },
  ];
  assert.deepEqual(cardsToTag(cards, 'Moments'), ['a', 'c']);
  assert.deepEqual(cardsToTag(cards, 'Vectors'), []);
});

test("an import's log says what topics its cards got, or why they got none", () => {
  assert.equal(importTopicsLine({ topicsAssigned: 5, topicsSuggested: 12 }), 'Topics: 5 cards given a topic, 12 given suggestions.');
  assert.equal(importTopicsLine({ topicsAssigned: 1, topicsSuggested: 0 }), 'Topics: 1 card given a topic.');
  assert.equal(importTopicsLine({ topicsAssigned: 0, topicsSuggested: 1 }), 'Topics: 1 card given suggestions.');
  assert.equal(importTopicsLine({ topicsAssigned: 0, topicsSuggested: 0 }), null);
  assert.equal(importTopicsLine({}), null, 'a report from before topics says nothing about them');
  const note = 'This subject has no topics yet: add some in Settings → Curriculum Taxonomy and MergeMark will suggest them.';
  assert.equal(importTopicsLine({ topicsAssigned: 0, topicsSuggested: 0, topicsNote: note }), note);
});

test('suggesting topics for untagged cards says what it did', () => {
  assert.equal(untaggedMessage({ cards: 0, assigned: 0, suggested: 0, subjectsWithoutTopics: [] }), 'Every card already has topics.');
  assert.equal(
    untaggedMessage({ cards: 120, assigned: 45, suggested: 70, subjectsWithoutTopics: [] }),
    '45 cards given a topic, 70 given suggestions.',
  );
  assert.equal(
    untaggedMessage({ cards: 10, assigned: 0, suggested: 4, subjectsWithoutTopics: ['GCSE Art'] }),
    '4 cards given suggestions. GCSE Art has no topics yet: add some in Curriculum Taxonomy, then run this again.',
  );
  assert.equal(
    untaggedMessage({ cards: 6, assigned: 0, suggested: 0, subjectsWithoutTopics: ['GCSE Art', 'A Level Music'] }),
    'GCSE Art and A Level Music have no topics yet: add some in Curriculum Taxonomy, then run this again.',
  );
});
