import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	langOf,
	lineTone,
	outcome,
	pieces,
	shape,
	unnumbered,
	type Tool
} from '../src/lib/outcome.ts';

const call = (name: string, output: string, rest: Partial<Tool> = {}) =>
	({ kind: 'tool', name, output, ok: true, ...rest }) as Tool;

test('a run of tests says how it went, whoever ran it', () => {
	const says = (output: string) => outcome(call('Bash', output));
	assert.deepEqual(says('test result: ok. 12 passed; 0 failed'), {
		text: '12 passed',
		tone: 'good'
	});
	assert.deepEqual(says('ℹ pass 378\nℹ fail 2'), { text: '2 failed, 378 passed', tone: 'bad' });
	assert.deepEqual(says(' Test Files  1 passed (1)\n      Tests  6 passed (6)'), {
		text: '6 passed',
		tone: 'good'
	});
	assert.deepEqual(says('a: 3 passed\nb: 4 passed'), { text: '7 passed', tone: 'good' });
});

test('a step says what came of it in a few words', () => {
	assert.equal(outcome(call('Bash', '')), null);
	assert.equal(outcome(call('Bash', 'ok\n'))?.text, 'ok');
	assert.equal(outcome(call('Bash', 'a\nb\nc\n'))?.text, '3 lines');
	assert.equal(
		outcome(call('Bash', ' 2 files changed, 10 insertions(+), 1 deletion(-)'))?.text,
		'2 files +10 −1'
	);
	assert.equal(outcome(call('Edit', '+a\n+b\n-c'))?.text, '+2 −1');
	assert.equal(outcome(call('Read', '1\ta\n2\tb'))?.text, '2 lines');
	assert.equal(outcome(call('Bash', '\u001b[32mgreen\u001b[0m'))?.text, 'green');
});

test('a failed step says why, else its exit code', () => {
	const failed = (output: string) => outcome(call('Bash', output, { ok: false }));
	assert.deepEqual(failed('Exit code 2\nls: a: No such file\nerror: it broke'), {
		text: 'error: it broke',
		tone: 'bad'
	});
	assert.equal(failed('Exit code 2')?.text, 'exit 2');
	assert.equal(failed('')?.text, 'failed');
});

test('output is read as what it is', () => {
	assert.equal(shape(call('Bash', 'diff --git a/x b/x\n@@ -1 +1 @@')), 'diff');
	assert.equal(shape(call('Bash', '{"a": 1}')), 'json');
	assert.equal(shape(call('Bash', '[info] a log')), 'lines');
	assert.equal(shape(call('Bash', 'fn main() {}', { command: 'cat src/main.rs' })), 'code');
	assert.equal(langOf(call('Bash', '', { command: 'cd /w && sed -n 1,20p a/b.ts' })), 'ts');
	assert.equal(langOf(call('Bash', '', { command: 'cat a.ts | head' })), null);
	assert.equal(unnumbered('  1\ta\n 12→b'), 'a\nb');
});

test('a line has the colour of what it says', () => {
	assert.equal(lineTone('error[E0308]: mismatched types', 'lines'), 'bad');
	assert.equal(lineTone('12 passed, 0 failed', 'lines'), 'good');
	assert.equal(lineTone('warning: unused import', 'lines'), 'warn');
	assert.equal(lineTone('   Compiling ccdash-core v0.1.0', 'lines'), 'dim');
	assert.equal(lineTone('+added', 'diff'), 'add');
	assert.equal(lineTone('+++ b/x', 'diff'), 'head');
});

test('notes, addresses and files in a line can be opened', () => {
	assert.deepEqual(pieces('see `ccdash--a-note` and https://a.example/b, src/lib/a.ts:12'), [
		{ text: 'see ' },
		{ text: 'ccdash--a-note', note: 'ccdash--a-note' },
		{ text: ' and ' },
		{ text: 'https://a.example/b,', url: 'https://a.example/b,' },
		{ text: ' ' },
		{ text: 'src/lib/a.ts:12', path: 'src/lib/a.ts:12' }
	]);
	assert.deepEqual(pieces('a **b** `c`', true), [
		{ text: 'a ' },
		{ text: 'b', bold: true },
		{ text: ' ' },
		{ text: 'c', code: true }
	]);
});
