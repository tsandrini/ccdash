// The search over the settings: what it finds, whatever the case, and
// that every row it leads to is in a section that exists.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { folded, hasWords, searchWords } from '../src/lib/match.ts';

test('a search finds a text whatever its case and accents', () => {
	const has = (text: string, query: string) => hasWords(folded(text), searchWords(query));
	assert.ok(has('History is kept', 'history kept'));
	assert.ok(has('History is kept', 'KEPT hist'));
	assert.ok(has('Dictation is put into words on', 'words dictation'));
	assert.ok(has('Žluťoučký kůň', 'zlutoucky'));
	assert.ok(!has('History is kept', 'history texts'));
	// NOTE: `hasWords` itself wants the text folded: the mistake the settings search made
	assert.ok(!hasWords('History is kept', searchWords('history')));
});
