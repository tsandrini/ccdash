import assert from 'node:assert/strict';
import { test } from 'node:test';
import { shellKey } from './keys.ts';

const key = { key: 'Backspace', ctrlKey: false, altKey: false, metaKey: false };

test('Ctrl+Backspace cuts a word', () => {
	assert.equal(shellKey({ ...key, ctrlKey: true }), '\x17');
});

test('every other key is left to xterm.js', () => {
	assert.equal(shellKey(key), null);
	assert.equal(shellKey({ ...key, altKey: true }), null);
	assert.equal(shellKey({ ...key, ctrlKey: true, altKey: true }), null);
	assert.equal(shellKey({ ...key, ctrlKey: true, metaKey: true }), null);
	assert.equal(shellKey({ ...key, key: 'h', ctrlKey: true }), null);
	assert.equal(shellKey({ ...key, key: 'Delete', ctrlKey: true }), null);
});
