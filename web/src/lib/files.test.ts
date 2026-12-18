// Files: the kind an address asks for, and the files a kind and a search
// leave.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { kindOf, KINDS, matching } from './files.ts';

const FILES = [
	{ kind: 'image', name: 'cart-badge.png' },
	{ kind: 'video', name: 'cart-e2e.webm' },
	{ kind: 'audio', name: 'voice-note.wav' },
	{ kind: 'file', name: 'Invoices-March.csv' }
] as const;
const names = (files: readonly { name: string }[]) => files.map((a) => a.name);

test('a kind the page offers is taken, any other is every kind', () => {
	for (const [kind] of KINDS) assert.equal(kindOf(kind), kind);
	assert.equal(kindOf('archive'), '');
	assert.equal(kindOf('Image'), '');
});

test('a kind leaves the files of that kind, in their order', () => {
	assert.deepEqual(names(matching(FILES, '', '')), names(FILES));
	for (const [kind] of KINDS.slice(1)) {
		const left = matching(FILES, kind, '');
		assert.equal(left.length, 1, kind);
		assert.equal(left[0].kind, kind);
	}
});

test('a search leaves the names with it in them, capitals or not, within the kind', () => {
	assert.deepEqual(names(matching(FILES, '', 'cart')), ['cart-badge.png', 'cart-e2e.webm']);
	assert.deepEqual(names(matching(FILES, 'video', 'CART ')), ['cart-e2e.webm']);
	assert.deepEqual(names(matching(FILES, '', 'invoices')), ['Invoices-March.csv']);
	assert.deepEqual(matching(FILES, 'audio', 'cart'), []);
	assert.deepEqual(names(matching(FILES, '', '   ')), names(FILES));
});
