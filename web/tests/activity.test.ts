import assert from 'node:assert/strict';
import { test } from 'node:test';
import { Activity } from '../src/lib/activity.ts';

const soon = () => new Promise((next) => setTimeout(next, 5));

test('nothing waited for is at rest at once', async () => {
	await new Activity(() => {}).rest();
});

test('it rests after the last request, and after one that follows from it', async () => {
	const activity = new Activity(() => {});
	const first = activity.begin();
	let rested = false;
	const rest = activity.rest().then(() => (rested = true));
	first();
	const second = activity.begin();
	await soon();
	assert.equal(rested, false);
	second();
	await rest;
	assert.equal(rested, true);
});
