// The lightbox: the files it takes, the neighbour it moves to (and that
// it stops at the ends), what it loads ahead, the click and the swipe
// that are its own.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Attachment } from './api/types.ts';
import { loaded, mediaOf, plainClick, step, swipe, SWIPE_PX } from './lightbox.ts';

const file = (id: string, kind: Attachment['kind']) =>
	({ id, kind, url: `/v/${id}`, name: `${id}.bin`, bytes: 10, created_at: 1 }) as Attachment;

const LIST = [
	{ id: 'a', kind: 'image' },
	{ id: 'b', kind: 'video' },
	{ id: 'c', kind: 'image' },
	{ id: 'd', kind: 'image' },
	{ id: 'e', kind: 'video' }
] as const;
const ids = (items: readonly { id: string }[]) => items.map((item) => item.id);

const click = {
	button: 0,
	ctrlKey: false,
	metaKey: false,
	shiftKey: false,
	altKey: false,
	defaultPrevented: false
};

test('pictures and videos with a link are shown, in their order; sound and other files are not', () => {
	const media = mediaOf([
		file('a', 'image'),
		file('b', 'audio'),
		file('c', 'video'),
		file('d', 'file'),
		{ ...file('e', 'image'), url: undefined }
	]);
	assert.deepEqual(ids(media), ['a', 'c']);
	assert.deepEqual(media[1], {
		id: 'c',
		kind: 'video',
		url: '/v/c',
		name: 'c.bin',
		bytes: 10,
		at: 1
	});
});

test('moving goes to the neighbour and stops at both ends', () => {
	assert.equal(step(LIST, 'a', 1), 'b');
	assert.equal(step(LIST, 'c', -1), 'b');
	assert.equal(step(LIST, 'a', -1), null);
	assert.equal(step(LIST, 'e', 1), null);
});

test('a file the list does not have moves nowhere', () => {
	assert.equal(step(LIST, 'x', 1), null);
	assert.equal(step(LIST, undefined, -1), null);
	assert.equal(step([], 'a', 1), null);
});

test('the open file and the pictures beside it are loaded, a video beside it is not', () => {
	assert.deepEqual(ids(loaded(LIST, 'c')), ['c', 'd']);
	assert.deepEqual(ids(loaded(LIST, 'b')), ['a', 'b', 'c']);
	assert.deepEqual(ids(loaded(LIST, 'e')), ['d', 'e']);
	assert.deepEqual(ids(loaded(LIST, 'a')), ['a']);
	assert.deepEqual(loaded(LIST, undefined), []);
	assert.deepEqual(loaded(LIST, 'x'), []);
});

test('a plain click is taken; one with a key held, another button or already taken is the browser’s', () => {
	assert.equal(plainClick(click), true);
	assert.equal(plainClick({ ...click, ctrlKey: true }), false);
	assert.equal(plainClick({ ...click, metaKey: true }), false);
	assert.equal(plainClick({ ...click, shiftKey: true }), false);
	assert.equal(plainClick({ ...click, altKey: true }), false);
	assert.equal(plainClick({ ...click, button: 1 }), false);
	assert.equal(plainClick({ ...click, defaultPrevented: true }), false);
});

test('a finger moved left is the next file, right the one before', () => {
	assert.equal(swipe(-SWIPE_PX, 0), 1);
	assert.equal(swipe(SWIPE_PX + 30, 10), -1);
});

test('a short move, or one more up or down than sideways, moves nothing', () => {
	assert.equal(swipe(-SWIPE_PX + 1, 0), 0);
	assert.equal(swipe(0, 0), 0);
	assert.equal(swipe(-60, 60), 0);
	assert.equal(swipe(80, -200), 0);
});
