// Search: the runs of a text its words are marked in.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { highlightParts, searchWords } from './match.ts';

const marked = (text: string, query: string) =>
	highlightParts(text, searchWords(query))
		.map((part) => (part.hit ? `[${part.text}]` : part.text))
		.join('');

test('every word is marked wherever it is', () => {
	assert.equal(marked('fix-login: the login form', 'log form'), 'fix-[log]in: the [log]in [form]');
	assert.equal(marked('abcd', 'ab bc'), '[abc]d');
});

test('accents and case do not matter; the text stays as it is', () => {
	assert.equal(marked('Žluťoučký kůň', 'KUN'), 'Žluťoučký [kůň]');
});

test('nothing searched, nothing marked', () => {
	assert.deepEqual(highlightParts('a b', []), [{ text: 'a b', hit: false }]);
	assert.deepEqual(highlightParts('', ['a']), []);
});
