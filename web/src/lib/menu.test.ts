// The context menu: whose menu a right click opens, and that one with
// nothing in it does not open.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { hasItems, isOurs, type Click, type MenuItem } from './menu.ts';

const CLICK: Click = { taken: false, shift: false, field: false, selected: false };
const item: MenuItem = {
	id: 'rename',
	label: 'Rename…',
	icon: (() => {}) as unknown as MenuItem['icon'],
	run: () => {}
};

test('a right click on a thing is ours', () => assert.equal(isOurs(CLICK), true));

test('the browser keeps its menu where it is the one wanted', () => {
	for (const why of ['taken', 'shift', 'field', 'selected'] as const)
		assert.equal(isOurs({ ...CLICK, [why]: true }), false, why);
});

test('a menu opens only with something in it', () => {
	assert.equal(hasItems(null), false);
	assert.equal(hasItems({ label: 'Late fees', groups: [] }), false);
	assert.equal(hasItems({ label: 'Late fees', groups: [[], []] }), false);
	assert.equal(hasItems({ label: 'Late fees', groups: [[], [item]] }), true);
});

test('one that cannot be done now still opens the menu: it says why', () => {
	const off = { ...item, why: 'desk is offline.' };
	assert.equal(hasItems({ label: 'Late fees', groups: [[off]] }), true);
});
