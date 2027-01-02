// What a rig keeps over a restart and takes from another hub
// (`scripts/prefs.ts`): the settings that were set and not the defaults,
// of those the looks and the editor, and when steps cannot type.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	asSet,
	named,
	prefsOf,
	setHere,
	since,
	vimAt,
	vimKeys,
	type Answered
} from '../scripts/prefs.ts';

const answered: Record<string, Answered> = {
	'notify.desk': { value: true, from: 'everywhere' },
	'composer.vim': { value: 'auto', from: 'everywhere' },
	'composer.numbers': { value: 'auto', from: null },
	'graph.view': { value: { zoom: 2 }, from: 'everywhere' },
	'composer.wrap': { value: false, from: 'workspace' }
};

test("what was set for the whole hub is kept, sorted; a default and a place's own are not", () => {
	assert.deepEqual(setHere(answered), {
		'composer.vim': 'auto',
		'graph.view': { zoom: 2 },
		'notify.desk': true
	});
	assert.deepEqual(Object.keys(setHere(answered)), ['composer.vim', 'graph.view', 'notify.desk']);
	assert.deepEqual(setHere({}), {});
});

test("what the data set by itself at the start is not the writer's", () => {
	const fresh = { 'knowledge.reflect': false, 'graph.view': { zoom: 1 } };
	assert.deepEqual(
		since({ 'composer.vim': 'on', 'knowledge.reflect': false, 'graph.view': { zoom: 2 } }, fresh),
		{ 'composer.vim': 'on', 'graph.view': { zoom: 2 } }
	);
	assert.deepEqual(since({ 'graph.view': { zoom: 1 } }, fresh), {});
	// NOTE: set back to what a default is, is still set: it differs from the start
	assert.deepEqual(since({ 'knowledge.reflect': true }, fresh), { 'knowledge.reflect': true });
	assert.deepEqual(since({ 'composer.vim': 'on' }, {}), { 'composer.vim': 'on' });
});

test('the looks and the editor are brought from another hub, what the hub does is not', () => {
	assert.deepEqual(prefsOf(setHere(answered)), {
		'composer.vim': 'auto',
		'graph.view': { zoom: 2 }
	});
	assert.deepEqual(
		prefsOf({
			'appearance.background': 'grid',
			'attachments.edge': 1,
			'private.keep': 2,
			// NOTE: names of projects: no look, and nobody else's to see
			'projects.pinned': ['ws/app']
		}),
		{ 'appearance.background': 'grid' }
	);
	// NOTE: a section is its whole first word: `composers.x` is not the composer's
	assert.deepEqual(prefsOf({ 'composers.x': 1, graph: 2 }), {});
});

test("a writer's texts stay on their hub: a picture of a chat would show them", () => {
	assert.deepEqual(
		prefsOf({
			'composer.quick_replies': ['Go on'],
			'composer.templates': [{ name: 'a', text: 'b' }],
			'composer.vimrc': 'imap jk <Esc>',
			'composer.vim': 'auto'
		}),
		{ 'composer.vimrc': 'imap jk <Esc>', 'composer.vim': 'auto' }
	);
});

test('a file that holds no settings holds none', () => {
	assert.deepEqual(asSet({ 'composer.vim': 'on' }), { 'composer.vim': 'on' });
	for (const not of [null, undefined, 'text', 3, true, ['composer.vim']])
		assert.deepEqual(asSet(not), {});
});

test('Vim keys are on everywhere, or where there is a mouse', () => {
	assert.equal(vimAt('on', true), true);
	assert.equal(vimAt('on', false), true);
	assert.equal(vimAt('auto', true), false);
	assert.equal(vimAt('auto', false), true);
	assert.equal(vimAt('off', false), false);
	assert.equal(vimAt(null, false), false);
});

test('how Vim keys are set is read off the answer', () => {
	assert.equal(vimKeys(answered), 'auto');
	assert.equal(vimKeys({ 'composer.vim': { value: 'on', from: 'everywhere' } }), 'on');
	assert.equal(vimKeys({ 'composer.vim': { value: 'off', from: 'everywhere' } }), null);
	assert.equal(vimKeys({ 'composer.vim': { value: 'off', from: null } }), null);
	// NOTE: a hub from before the setting has no Vim keys
	assert.equal(vimKeys({}), null);
});

test('keys are named up to a few and counted beyond', () => {
	assert.equal(named([]), 'none');
	assert.equal(named(['a', 'b']), 'a, b');
	assert.equal(named(['a', 'b', 'c', 'd', 'e', 'f']), 'a, b, c, d and 2 more');
	assert.equal(named(['a', 'b', 'c'], 2), 'a, b and 1 more');
});
