import assert from 'node:assert/strict';
import { test } from 'node:test';
import { asideOf } from './shell-aside.ts';

const screen = (width: number, height: number) => ({
	roomy: width >= 1024,
	wide: width >= 1280,
	portrait: height >= width
});

test('a vertical monitor has the side pane under the chat, with the sessions shown or not', () => {
	assert.equal(asideOf(screen(1080, 1920), true), 'under');
	assert.equal(asideOf(screen(1080, 1920), false), 'under');
	assert.equal(asideOf(screen(1200, 1920), true), 'under');
});

test('a desktop has it beside the chat', () => {
	assert.equal(asideOf(screen(1440, 900), true), 'beside');
	assert.equal(asideOf(screen(1440, 2560), true), 'beside');
});

test('a small landscape screen has it beside only once the sessions are put away', () => {
	assert.equal(asideOf(screen(1180, 820), true), 'over');
	assert.equal(asideOf(screen(1180, 820), false), 'beside');
});

test('a phone and a tablet held upright have it over the page', () => {
	assert.equal(asideOf(screen(390, 844), false), 'over');
	assert.equal(asideOf(screen(820, 1180), true), 'over');
});
