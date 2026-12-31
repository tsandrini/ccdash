// A draft on two devices and the hub: what is typed on one is on the
// other, and what was sent or emptied on one does not come back from the
// other.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { Drafts, type Kept } from '../src/lib/draft-sync.ts';

const PAUSE = 5;
const settled = () => sleep(PAUSE * 6);
const ONE = 'session:one';
const TWO = 'session:two';

/** A hub that can be away or slow, and counts what is written to it. */
class Hub {
	drafts = new Map<string, string>();
	away = false;
	slow = 0;
	writes: [string, string][] = [];
	editing = false;
}

/** A browser: its storage outlives its panel, `reload` opens a new one. */
class Device {
	hub: Hub;
	storage = new Map<string, Kept>();
	ready = true;
	mayReply = true;
	drafts!: Drafts;
	constructor(hub: Hub) {
		this.hub = hub;
		this.reload();
	}
	reload() {
		const { hub, storage } = this;
		this.drafts = new Drafts(
			{
				ready: () => this.ready,
				onHub: () => this.mayReply,
				told: (key) =>
					hub.drafts.has(key) ? { text: hub.drafts.get(key)!, editing: hub.editing } : undefined,
				read: (key) => storage.get(key) ?? { text: '', hub: null },
				keep: (key, kept) => storage.set(key, kept),
				async put(key, text) {
					if (hub.slow) await sleep(hub.slow);
					if (hub.away) throw new Error('away');
					hub.writes.push([key, text]);
					if (text.trim()) hub.drafts.set(key, text);
					else hub.drafts.delete(key);
					return text.trim() ? text : '';
				}
			},
			PAUSE
		);
	}
}

test('what is typed on one device opens on the other, in its session alone', async () => {
	const hub = new Hub();
	const [work, home] = [new Device(hub), new Device(hub)];
	assert.equal(work.drafts.open(ONE), '');
	work.drafts.note(ONE, 'half a thought');
	await settled();
	assert.equal(home.drafts.open(ONE), 'half a thought');
	assert.equal(home.drafts.open(TWO), '');
	home.drafts.note(ONE, 'half a thought, and the rest');
	await settled();
	assert.equal(work.drafts.heard(ONE), 'half a thought, and the rest');
	assert.deepEqual([...hub.drafts.keys()], [ONE]);
});

test('a field as it opened writes nothing', async () => {
	const hub = new Hub();
	hub.drafts.set(ONE, 'kept');
	const device = new Device(hub);
	device.drafts.note(ONE, device.drafts.open(ONE));
	device.drafts.note(TWO, device.drafts.open(TWO));
	await settled();
	assert.deepEqual(hub.writes, []);
});

test('sent on one device, it leaves the field that is open on the other', async () => {
	const hub = new Hub();
	const [work, home] = [new Device(hub), new Device(hub)];
	work.drafts.open(ONE);
	work.drafts.note(ONE, 'send me');
	await settled();
	assert.equal(home.drafts.open(ONE), 'send me');
	work.drafts.clear(ONE);
	await settled();
	assert.equal(home.drafts.heard(ONE), '');
	assert.equal(hub.drafts.size, 0);
});

test('sent while the other device was closed, its copy does not come back', async () => {
	const hub = new Hub();
	const [work, home] = [new Device(hub), new Device(hub)];
	work.drafts.open(ONE);
	work.drafts.note(ONE, 'send me');
	await settled();
	home.drafts.open(ONE);
	work.drafts.clear(ONE);
	await settled();
	home.reload();
	assert.equal(home.drafts.open(ONE), '');
	await settled();
	assert.equal(hub.drafts.size, 0);
	assert.equal(home.storage.get(ONE)?.text, '');
});

test('the same when the panel opens before the hub is heard', async () => {
	const hub = new Hub();
	const home = new Device(hub);
	home.storage.set(ONE, { text: 'send me', hub: 'send me' });
	home.ready = false;
	assert.equal(home.drafts.open(ONE), 'send me');
	home.drafts.note(ONE, 'send me');
	assert.equal(home.drafts.heard(ONE), null);
	await settled();
	assert.deepEqual(hub.writes, []);
	home.ready = true;
	assert.equal(home.drafts.heard(ONE), '');
});

test('a copy from before the hub was noted goes when the hub has none', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	device.storage.set(ONE, { text: "another session's", hub: null });
	assert.equal(device.drafts.open(ONE), '');
	await settled();
	assert.deepEqual(hub.writes, []);
});

test('typed without the hub, it goes up once the hub is back', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	device.drafts.open(ONE);
	hub.away = true;
	device.drafts.note(ONE, 'on the train');
	await settled();
	assert.equal(hub.drafts.size, 0);
	hub.away = false;
	assert.equal(device.drafts.heard(ONE), null);
	await settled();
	assert.equal(hub.drafts.get(ONE), 'on the train');
});

test('typed and closed at once, it goes up when the session is opened again', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	device.storage.set(ONE, { text: 'quick', hub: '' });
	assert.equal(device.drafts.open(ONE), 'quick');
	await settled();
	assert.equal(hub.drafts.get(ONE), 'quick');
});

test('more typed here than was sent elsewhere stays', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	hub.drafts.set(ONE, 'send me');
	device.drafts.open(ONE);
	device.drafts.note(ONE, 'send me, and this');
	hub.drafts.delete(ONE);
	assert.equal(device.drafts.heard(ONE), null);
	await settled();
	assert.equal(hub.drafts.get(ONE), 'send me, and this');
});

test('a newer draft on the hub wins over what a device had left behind', () => {
	const hub = new Hub();
	const device = new Device(hub);
	device.storage.set(ONE, { text: 'old, a word more', hub: 'old' });
	hub.drafts.set(ONE, 'written at home since');
	assert.equal(device.drafts.open(ONE), 'written at home since');
});

test('sent while its last words are on their way: nothing stays on the hub', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	hub.slow = PAUSE * 2;
	device.drafts.open(ONE);
	device.drafts.note(ONE, 'send me');
	const going = device.drafts.flush(ONE);
	device.drafts.clear(ONE);
	await going;
	await settled();
	assert.equal(hub.drafts.size, 0);
	assert.deepEqual(
		hub.writes.map(([, text]) => text),
		['send me', '']
	);
});

test('sent, but the hub could not be told: it is told at the next opening', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	hub.drafts.set(ONE, 'send me');
	device.drafts.open(ONE);
	hub.away = true;
	device.drafts.clear(ONE);
	await settled();
	hub.away = false;
	device.reload();
	assert.equal(device.drafts.open(ONE), '');
	await settled();
	assert.equal(hub.drafts.size, 0);
});

test('while an editor has it, the field waits', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	device.drafts.open(ONE);
	device.drafts.agreed(ONE, 'to edit');
	hub.drafts.set(ONE, 'to edit');
	hub.editing = true;
	assert.equal(device.drafts.heard(ONE), null);
	hub.editing = false;
	hub.drafts.set(ONE, 'edited');
	assert.equal(device.drafts.heard(ONE), 'edited');
});

test('what an editor saved wins over a write that was refused meanwhile', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	hub.slow = PAUSE * 2;
	device.drafts.open(ONE);
	device.drafts.note(ONE, 'to edit');
	const going = device.drafts.flush(ONE);
	hub.away = true;
	hub.drafts.set(ONE, 'to edit');
	device.drafts.agreed(ONE, 'to edit');
	await going;
	hub.away = false;
	hub.drafts.set(ONE, 'edited');
	assert.equal(device.drafts.heard(ONE), 'edited');
	await settled();
	assert.equal(hub.drafts.get(ONE), 'edited');
});

test('a token that may not reply keeps its text on the device', async () => {
	const hub = new Hub();
	const device = new Device(hub);
	device.mayReply = false;
	device.drafts.open(ONE);
	device.drafts.note(ONE, 'only here');
	await settled();
	assert.deepEqual(hub.writes, []);
	device.reload();
	assert.equal(device.drafts.open(ONE), 'only here');
	hub.drafts.set(ONE, "the owner's");
	assert.equal(device.drafts.heard(ONE), null);
});
