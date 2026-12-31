// What a background task's end says, and which step had started it.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Exchange } from '../src/lib/api/types.ts';
import { begun, ending, endings } from '../src/lib/ended.ts';

test('an end that went well is one word, any other says what happened', () => {
	assert.deepEqual(ending('completed', 'completed (exit code 0)'), {
		text: 'finished',
		tone: 'plain'
	});
	assert.deepEqual(ending('completed', 'finished'), { text: 'finished', tone: 'plain' });
	assert.deepEqual(ending('failed', 'failed with exit code 2'), {
		text: 'failed (exit 2)',
		tone: 'bad'
	});
	assert.deepEqual(ending('failed', 'failed'), { text: 'failed', tone: 'bad' });
	assert.deepEqual(ending('failed', 'failed: API error "x" was raised'), {
		text: 'failed',
		tone: 'bad',
		why: 'API error "x" was raised'
	});
	assert.equal(ending('failed', 'failed (exit code 2)').why, undefined);
	assert.equal(ending('stopped', 'was stopped').why, undefined);
	assert.equal(ending('killed', 'was killed').tone, 'bad');
	assert.equal(ending('stopped', 'was stopped').tone, 'warn');
	assert.deepEqual(ending(null, 'stream ended'), { text: 'stream ended', tone: 'plain' });
	assert.equal(ending('completed', 'completed (exit code 3)').tone, 'bad');
});

const step = (id: number, description: string, name = 'Bash') => ({
	kind: 'tool',
	id,
	name,
	description,
	ok: true
});
const ex = (id: number, items: unknown[], told?: string, source = 'shell') =>
	({ id, items, task: told ? { source, name: told } : null }) as unknown as Exchange;

test('a command that ended is led back to the step of its name before it', () => {
	const found = begun([
		ex(1, [step(10, 'Check'), step(11, 'Build')]),
		ex(2, [step(12, 'Check')], 'Check'),
		ex(3, [step(13, 'Test')], 'Check'),
		ex(4, [], 'Build'),
		ex(5, [], 'Not loaded'),
		ex(6, [], 'Test', 'monitor'),
		ex(7, [], 'Build')
	]);
	assert.deepEqual(
		[...found].map(([id, t]) => [id, t.id]),
		[
			[2, 10],
			[3, 12],
			[4, 11]
		]
	);
});

test('one that ran in the foreground did not start it, and of two nobody knows which', () => {
	const found = begun([
		ex(1, [step(10, 'Check')]),
		ex(2, [{ ...step(11, 'Check'), output: '6 passed' }]),
		ex(3, [{ ...step(12, 'Check'), ok: false }]),
		ex(4, [step(13, 'Build'), step(14, 'Build')], 'Check'),
		ex(5, [], 'Build')
	]);
	assert.deepEqual(
		[...found].map(([id, t]) => [id, t.id]),
		[[4, 10]]
	);
});

test('the step that started it knows how it ended and how long it ran', () => {
	const chat = [
		{ id: 1, at: 1000, items: [{ ...step(10, 'Check'), at: 1500 }], task: null },
		{
			id: 2,
			at: 61_500,
			items: [],
			task: {
				source: 'shell',
				name: 'Check',
				status: 'failed',
				summary: 'failed with exit code 1'
			}
		}
	] as unknown as Exchange[];
	assert.deepEqual(endings(chat, begun(chat)).get(10), {
		text: 'failed (exit 1)',
		tone: 'bad',
		took: 60_000
	});
});
