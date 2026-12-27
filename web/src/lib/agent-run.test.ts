import assert from 'node:assert/strict';
import { test } from 'node:test';
import { calls, opening, outcome, stamp, took, unsettled, worked } from './agent-run.ts';
import type { AgentRound, AgentRun, Item, Subagent } from './api/types';

const tool = (at: number) => ({ kind: 'tool', id: at, at }) as Item;
const round = (at: number, more: Partial<AgentRound> = {}): AgentRound => ({
	at,
	ended_at: null,
	told_html: '',
	items: [],
	omitted: 0,
	result_html: null,
	...more
});
const run = (...rounds: AgentRound[]): AgentRun => ({
	id: 'a1',
	agent_type: 'Explore',
	description: null,
	above: [],
	rounds
});
const sub = (more: Partial<Subagent> = {}) =>
	({ id: 'a1', started_at: 0, tools: 0, tool: null, ended_at: null, ...more }) as Subagent;

test('a task opens with its first words, without markup', () => {
	assert.equal(
		opening(
			'<p>Check <strong>every</strong> <code>a &lt; b</code></p>\n<ul>\n<li>one</li>\n</ul>\n'
		),
		'Check every a < b one'
	);
	assert.equal(opening('<p>&amp;lt; stays</p>'), '&lt; stays', 'unescaped once');
	assert.equal(opening('<p>abcdef</p>', 3), 'abc');
	assert.equal(opening(''), '');
});

test('the stamp moves with every step, and when it is woken', () => {
	const seen = [
		sub(),
		sub({ tool: { started_at: 5 } as Subagent['tool'] }),
		sub({ tools: 1 }),
		sub({ tools: 1, ended_at: 9 }),
		sub({ started_at: 20 })
	].map(stamp);
	assert.equal(new Set(seen).size, seen.length);
	assert.equal(stamp(undefined), '');
});

test('calls are counted over the rounds, with those not loaded', () => {
	const nested = { kind: 'subagent', id: 9, at: 9 } as Item;
	assert.equal(
		calls(run(round(0, { items: [tool(1), nested], omitted: 40 }), round(5, { items: [tool(6)] }))),
		42
	);
});

test('a round lasts to its answer, the next message, or now', () => {
	const r = run(
		round(0, { items: [tool(5)] }),
		round(10, { ended_at: 30, result_html: 'x' }),
		round(100, { items: [tool(140)] })
	);
	assert.equal(took(r, 0, sub(), 500), 10, 'the next message came first');
	assert.equal(took(r, 1, sub(), 500), 20);
	assert.equal(took(r, 2, sub(), 500), 400, 'it works');
	assert.equal(took(r, 2, sub({ ended_at: 150 }), 500), 50, 'it was stopped');
	assert.equal(took(r, 2, undefined, 500), 40, 'long ago: up to its last step');
	assert.equal(worked(r, undefined, 500), 70, 'what lies between is not its');
	assert.equal(took(run(round(10)), 0, undefined, 500), 0);
});

test('a round ends with an answer, in silence, stopped, or not yet', () => {
	assert.equal(outcome(round(0, { ended_at: 1, result_html: '<p>x</p>' }), true, false), 'answer');
	assert.equal(outcome(round(0, { ended_at: 1, result_html: '' }), true, false), 'silent');
	assert.equal(outcome(round(0), true, false), 'stopped');
	assert.equal(outcome(round(0), true, true), 'open');
	assert.equal(outcome(round(0), false, false), 'open', 'the next message came first');
	assert.equal(outcome(round(0, { ended_at: 1, result_html: 'x' }), true, true), 'answer');
});

test('an end its session tells of and the run does not have is asked for again', () => {
	const open = run(round(0, { ended_at: 5 }), round(6));
	assert.equal(unsettled(open, sub({ ended_at: 9 })), true);
	assert.equal(unsettled(open, sub()), false, 'it works');
	assert.equal(unsettled(open, undefined), false, 'not listed: nothing says it ended');
	assert.equal(unsettled(run(round(0, { ended_at: 9 })), sub({ ended_at: 9 })), false);
});
