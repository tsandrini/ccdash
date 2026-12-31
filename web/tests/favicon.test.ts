// The number on the tab's icon.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { badged } from '../src/lib/favicon.ts';

test('the icon as it is served takes a number, and more than nine is 9+', () => {
	const icon = readFileSync(new URL('../static/icon.svg', import.meta.url), 'utf8');
	assert.match(badged(icon, 2), />2<\/text><\/svg>$/);
	assert.match(badged(icon, 12), />9\+<\/text><\/svg>$/);
	assert.ok(badged(icon, 2).startsWith(icon.trimEnd().slice(0, -'</svg>'.length)));
});
