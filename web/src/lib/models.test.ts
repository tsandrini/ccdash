import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { HostModel } from './api/types';
import { customModel, effortChoices, modelChoices, modelName } from './models.ts';

const model = (
	value: string,
	resolved: string | null,
	label: string,
	efforts = ['low', 'high', 'max']
): HostModel => ({ value, resolved, label, description: 'For work', efforts });

/** Claude Code's list in its own order: the current ones first, older last. */
const HOST = [
	model('opus', 'claude-opus-5-6', 'Opus 5.6'),
	model('claude-opus-5-5', 'claude-opus-5-5', 'Opus 5.5'),
	model('fable', 'claude-fable-5-2', 'Fable 5.2'),
	model('haiku', 'claude-haiku-5-5', 'Haiku 5.5'),
	model('claude-haiku-4-5-20251001', 'claude-haiku-4-5-20251001', 'Haiku 4.5', []),
	model('claude-opus-5', 'claude-opus-5', 'Opus 5')
];
const group = (rows: ReturnType<typeof modelChoices>, name: string) =>
	rows.filter((r) => r.group === name).map((r) => r.value);

test('a host offers its default, its aliases, then each family of versions', () => {
	const rows = modelChoices(HOST);
	assert.deepEqual(group(rows, 'Latest'), ['', 'opus', 'fable', 'haiku']);
	assert.deepEqual(group(rows, 'Versions'), [
		'claude-opus-5-6',
		'claude-opus-5-5',
		'claude-opus-5',
		'claude-fable-5-2',
		'claude-haiku-5-5',
		'claude-haiku-4-5-20251001'
	]);
	// the select draws a group once: its rows stand together
	const headings = rows.map((r) => r.group).filter((g, i, all) => g !== all[i - 1]);
	assert.deepEqual(headings, ['Latest', 'Versions']);
});

test('an alias says which version it is now, once', () => {
	const hint = (m: HostModel) => modelChoices([m]).find((r) => r.value === m.value)?.hint;
	assert.equal(hint(HOST[0]), 'Opus 5.6 · For work');
	assert.equal(
		hint({ ...HOST[0], description: 'Opus 5.6 · For work · $4/$20' }),
		'Opus 5.6 · For work · $4/$20'
	);
	assert.equal(hint({ ...HOST[0], description: '' }), 'Opus 5.6');
});

test('a version listed by itself and behind an alias is one row', () => {
	const rows = modelChoices([HOST[0], model('claude-opus-5-6', 'claude-opus-5-6', 'Opus 5.6')]);
	assert.deepEqual(group(rows, 'Versions'), ['claude-opus-5-6']);
});

test('a 1M context variant is told from the plain one', () => {
	const rows = modelChoices([
		HOST[0],
		model('opus[1m]', 'claude-opus-5-6[1m]', 'Opus (1M context)')
	]);
	assert.deepEqual(
		rows.filter((r) => r.group === 'Versions').map((r) => r.label),
		['Opus 5.6', 'Opus 5.6 (1M context)']
	);
});

test('a host that has not said offers the aliases and no version', () => {
	const rows = modelChoices([]);
	assert.deepEqual(group(rows, 'Latest'), ['', 'fable', 'opus', 'sonnet', 'haiku']);
	assert.deepEqual(group(rows, 'Versions'), []);
});

test('the levels are those the picked model takes', () => {
	const levels = (name: string, models = HOST) => effortChoices(models, name).map((e) => e.value);
	const all = ['', 'low', 'medium', 'high', 'xhigh', 'max'];
	assert.deepEqual(levels('opus'), ['', 'low', 'high', 'max']);
	assert.deepEqual(levels('claude-opus-5-6'), ['', 'low', 'high', 'max']);
	assert.deepEqual(levels('claude-opus-5-6[1m]'), ['', 'low', 'high', 'max']);
	assert.deepEqual(levels('claude-haiku-4-5-20251001'), ['']);
	// the host's own model, one it does not list, a host that has not said
	assert.deepEqual(levels(''), all);
	assert.deepEqual(levels('claude-opus-9'), all);
	assert.deepEqual(levels('opus', []), all);
});

test('a full name reads as family and version, a date left out', () => {
	assert.equal(modelName('claude-opus-5-6'), 'Opus 5.6');
	assert.equal(modelName('claude-opus-5'), 'Opus 5');
	assert.equal(modelName('claude-haiku-4-5-20251001'), 'Haiku 4.5');
	assert.equal(modelName('claude-sonnet-4-20250514'), 'Sonnet 4');
	assert.equal(modelName('my-own-model'), 'my-own-model');
	assert.equal(modelName(null), null);
});

test('a typed name is taken as the collector takes it', () => {
	assert.equal(customModel('claude-opus-6')?.value, 'claude-opus-6');
	assert.equal(customModel('--help'), null);
	assert.equal(customModel('a b'), null);
});
