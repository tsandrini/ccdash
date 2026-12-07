// What a row on a workspace's or a project's Settings tab says about where
// its value comes from, and how a value reads in a sentence.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { originOf, sayValue } from '../src/lib/settings.ts';

test('a row says where its value comes from', () => {
	assert.deepEqual(
		[originOf('project', 'project').text, originOf('project', 'project').own],
		['Set for this project', true]
	);
	assert.deepEqual(
		[originOf('workspace', 'workspace').text, originOf('workspace', 'workspace').own],
		['Set for this workspace', true]
	);
	assert.deepEqual(
		[originOf('workspace', 'project').text, originOf('workspace', 'project').own],
		['As its workspace', false]
	);
	assert.equal(originOf('everywhere', 'project').text, 'As everywhere');
	assert.equal(originOf('everywhere', 'workspace').text, 'As everywhere');
	assert.deepEqual(
		[originOf(null, 'project').text, originOf(null, 'project').own],
		['Default', false]
	);
	// the longer words say what a change here does
	assert.match(originOf('everywhere', 'project').title, /sets it for this project only/);
	assert.match(originOf('project', 'project').title, /^This project has its own value/);
});

test('a value reads as words', () => {
	assert.equal(sayValue({ type: 'switch' }, true), 'on');
	assert.equal(sayValue({ type: 'switch' }, false), 'off');
	const kind = { type: 'choice', options: [{ value: 'auto', label: 'Auto' }] };
	assert.equal(sayValue(kind, 'auto'), 'Auto');
	assert.equal(sayValue(kind, 'gone'), 'gone');
	assert.equal(sayValue({ type: 'number' }, 15), '15');
	assert.equal(sayValue({ type: 'list' }, ['a']), '["a"]');
});
