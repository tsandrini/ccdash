import assert from 'node:assert/strict';
import { test } from 'node:test';
import { entryParts } from './notes.ts';

test('an entry is its first line, and what follows it', () => {
	assert.deepEqual(
		entryParts({ title: 'Pins lan…', excerpt: 'Pins landed - each device has them' }),
		{ head: 'Pins landed', rest: 'each device has them' }
	);
	assert.deepEqual(entryParts({ title: 'Landed', excerpt: '- Landed. And **more** of it' }), {
		head: 'Landed',
		rest: 'And more of it'
	});
	// NOTE: a title cut short with nothing to end the line is all there is
	assert.deepEqual(entryParts({ title: 'One lo…', excerpt: 'One long line without an end' }), {
		head: 'One long line without an end',
		rest: ''
	});
});

test('a link to a note is its name, and an underscore stays', () => {
	assert.deepEqual(
		entryParts({ title: 'CCDASH_RIG_SHELLS', excerpt: 'CCDASH_RIG_SHELLS - see [[ccdash--rig]]' }),
		{ head: 'CCDASH_RIG_SHELLS', rest: 'see ccdash--rig' }
	);
});

test('an excerpt that does not start as the title does is all of the rest', () => {
	assert.deepEqual(entryParts({ title: 'A title', excerpt: 'Something else' }), {
		head: 'A title',
		rest: 'Something else'
	});
});
