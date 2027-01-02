import assert from 'node:assert/strict';
import { test } from 'node:test';
import { arrangementsOf, carried, keyOf, monitorOf, withMonitor, type Told } from './monitors.ts';

const told = (width: number, height: number, more: Partial<Told> = {}): Told => ({
	width,
	height,
	ratio: 1,
	zooms: false,
	inner: { width: 1200, height: 900 },
	fullscreen: false,
	touch: false,
	...more
});

test('a monitor is the same at every zoom', () => {
	// What Firefox says of a 4K monitor at 100, 110, 150 and 80 percent
	const said = [
		[3840, 2160, 1],
		[3520, 1980, 12 / 11],
		[2560, 1440, 1.5],
		[4800, 2700, 0.8]
	];
	for (const [w, h, ratio] of said)
		assert.deepEqual(monitorOf(told(w, h, { ratio, zooms: true })), { width: 3840, height: 2160 });
	// Chromium says the same size, and another ratio
	assert.deepEqual(monitorOf(told(3840, 2160, { ratio: 1.5 })), { width: 3840, height: 2160 });
});

test('a browser that hides the monitor is found out', () => {
	const inner = { width: 1920, height: 1914 };
	assert.equal(monitorOf(told(1920, 1914, { ratio: 2, zooms: true, inner })), null);
	const full = { zooms: true, inner: { width: 3840, height: 2160 }, fullscreen: true };
	assert.deepEqual(monitorOf(told(3840, 2160, full)), { width: 3840, height: 2160 });
	assert.equal(monitorOf(told(0, 0)), null);
});

test('a tablet that is turned is another screen, also where its size stays', () => {
	const ipad = { touch: true, held: 'landscape-primary' };
	assert.deepEqual(monitorOf(told(820, 1180, ipad)), { width: 1180, height: 820 });
	assert.deepEqual(monitorOf(told(1180, 820, ipad)), { width: 1180, height: 820 });
});

test('two sizes that differ by rounding are one monitor', () => {
	assert.equal(keyOf({ width: 1365, height: 769 }, ['upright', '1366x768']), '1366x768');
	assert.equal(keyOf({ width: 1920, height: 1080 }, ['1366x768']), '1920x1080');
});

test('a new monitor starts as the last one, and is its own from then on', () => {
	const first = withMonitor({}, '3840x2160', 'wide', 1);
	first['3840x2160'].kept = { places: { dock: 'bottom' }, docks: { a: { open: true } } };
	const both = withMonitor(first, '1080x1920', 'upright', 2);
	assert.deepEqual(both['1080x1920'].kept, { places: { dock: 'bottom' } });
	assert.deepEqual(both['3840x2160'], first['3840x2160']);
	assert.equal(withMonitor(both, '1080x1920', 'upright', 3), both);
});

test('what was kept by the shape of the window goes to the first monitor of that shape', () => {
	const old = carried({
		'ccdash.places': '{"wide":{"dock":"right"},"upright":{"dock":"float"}}',
		'ccdash.size.pane': '20',
		'ccdash.size.pane-upright': '14',
		'ccdash.side': '{"layout":"recent"}',
		'ccdash.token': 'x'
	});
	const desk = withMonitor(old, '3840x2160', 'wide', 1);
	const all = withMonitor(desk, '1080x1920', 'upright', 2);
	assert.deepEqual(all['3840x2160'].kept, {
		places: { dock: 'right' },
		sizes: { pane: 20 },
		side: { layout: 'recent' }
	});
	assert.deepEqual(all['1080x1920'].kept, {
		places: { dock: 'float' },
		sizes: { pane: 14 },
		side: { layout: 'recent' }
	});
	assert.deepEqual(carried({ 'ccdash.token': 'x' }), {});
});

test('what is no arrangement is left out', () => {
	assert.deepEqual(arrangementsOf('{"a":1,"b":{"at":1,"kept":{}}}'), { b: { at: 1, kept: {} } });
	for (const junk of [null, '', '[1]', '3', '{']) assert.deepEqual(arrangementsOf(junk), {});
});
