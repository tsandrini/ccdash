import assert from 'node:assert/strict';
import { test } from 'node:test';
import { followFont, isAnswer, SMALLEST, staysHere } from './follow.ts';

test('the text shrinks until the other size fits, and never grows', () => {
	const room = { cols: 100, rows: 50 };
	assert.equal(followFont(13, room, { cols: 200, rows: 50 }), 6.5);
	assert.equal(followFont(13, room, { cols: 100, rows: 65 }), 10);
	assert.equal(followFont(13, room, { cols: 45, rows: 20 }), 13);
	assert.equal(followFont(12, { cols: 45, rows: 40 }, { cols: 300, rows: 60 }), SMALLEST);
});

test('what the terminal says by itself is told from what is typed', () => {
	// cursor, device, mode, version, colour, focus
	for (const answer of [
		'\x1b[12;40R',
		'\x1b[?1;2c',
		'\x1b[>0;276;0c',
		'\x1b[0n',
		'\x1b[?2026;2$y',
		'\x1bP>|xterm.js(6.0.0)\x1b\\',
		'\x1b]11;rgb:ffff/ffff/ffff\x1b\\',
		'\x1b[I',
		'\x1b[O'
	])
		assert.ok(isAnswer(answer) && staysHere(answer), JSON.stringify(answer));
	// letters, arrows, Home, Delete, Alt+b, a paste, Escape
	for (const key of ['ls\r', '\x1b[A', '\x1bOH', '\x1b[3~', '\x1bb', '\x1b[200~x\x1b[201~', '\x1b'])
		assert.ok(!isAnswer(key) && !staysHere(key), JSON.stringify(key));
	for (const mouse of ['\x1b[<35;10;5M', '\x1b[<0;10;5m', '\x1b[M !!'])
		assert.ok(staysHere(mouse) && !isAnswer(mouse), JSON.stringify(mouse));
});
