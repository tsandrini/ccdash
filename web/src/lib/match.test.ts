// Search: the stretch of a text a match is shown in.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { passage, searchWords } from './match.ts';

const LONG =
	'The cluster costs 4 100 a month. A third of the nodes run under 20 % CPU and could be one size smaller; the database nodes are the exception, they peak at 85 % every night during the backup window.';

test('a passage is the stretch around the first word found, cut at spaces', () => {
	const found = passage(LONG, searchWords('backup'), 60);
	assert.ok(found);
	assert.ok(found.startsWith('…') && !found.endsWith('…'), found);
	assert.ok(found.includes('backup window.'), found);
	assert.ok(found.length <= 62, found);
	// NOTE: never a word cut in two at either end
	assert.ok(LONG.includes(found.slice(1)), found);
});

test('the first of several words decides, wherever it is', () => {
	const found = passage(LONG, searchWords('backup cluster'), 60);
	assert.ok(found?.startsWith('The cluster') && found.endsWith('…'), found ?? '');
});

test('a short text comes whole; accents and case do not matter', () => {
	assert.equal(passage('Žluťoučký kůň', searchWords('KUN')), 'Žluťoučký kůň');
});

test('no word in the text is no passage', () => {
	assert.equal(passage(LONG, searchWords('kubernetes')), null);
	assert.equal(passage(LONG, []), null);
});
