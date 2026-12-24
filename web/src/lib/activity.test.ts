// The activity line's thresholds: quick requests do not show it, and it
// neither flashes nor blinks between requests.
import assert from 'node:assert/strict';
import { beforeEach, mock, test } from 'node:test';
import { Activity } from './activity.ts';

let shown = false;
let activity: Activity;

beforeEach(() => {
	mock.timers.reset();
	mock.timers.enable({ apis: ['setTimeout', 'Date'] });
	shown = false;
	activity = new Activity((visible) => (shown = visible));
});

test('a wait shorter than the threshold never shows', () => {
	const end = activity.begin();
	mock.timers.tick(299);
	end();
	mock.timers.tick(1000);
	assert.equal(shown, false);
});

test('a longer one shows, and stays long enough to be read', () => {
	const end = activity.begin();
	mock.timers.tick(300);
	assert.equal(shown, true);
	end();
	mock.timers.tick(499);
	assert.equal(shown, true);
	mock.timers.tick(1);
	assert.equal(shown, false);
});

test('a request that follows another does not make it blink', () => {
	const first = activity.begin();
	mock.timers.tick(2000);
	first();
	mock.timers.tick(149);
	const second = activity.begin();
	mock.timers.tick(1000);
	assert.equal(shown, true);
	second();
	mock.timers.tick(149);
	assert.equal(shown, true);
	mock.timers.tick(1);
	assert.equal(shown, false);
});

test('only continuous waiting brings it up', () => {
	const first = activity.begin();
	mock.timers.tick(200);
	first();
	mock.timers.tick(50);
	activity.begin();
	mock.timers.tick(200);
	assert.equal(shown, false);
	mock.timers.tick(100);
	assert.equal(shown, true);
});

test('of several waits the last one ends it, and each counts once', () => {
	const [a, b] = [activity.begin(), activity.begin()];
	mock.timers.tick(300);
	a();
	a();
	mock.timers.tick(5000);
	assert.equal(shown, true);
	b();
	mock.timers.tick(150);
	assert.equal(shown, false);
});

test('a wait ends when its work fails too', async () => {
	await assert.rejects(activity.track(Promise.reject(new Error('boom'))), /boom/);
	assert.equal(await activity.track(Promise.resolve(7)), 7);
	mock.timers.tick(1000);
	assert.equal(shown, false);
});
