import assert from 'node:assert/strict';
import { test } from 'node:test';
import { pathAt, rank, written } from './paths.ts';

/** The path at `|` in a text. */
const at = (marked: string) => {
	const caret = marked.indexOf('|');
	const found = pathAt(marked.replace('|', ''), caret);
	return found && [found.dir, found.name];
};

test('a path starts with /, ./, ../ or ~/', () => {
	assert.deepEqual(at('/|'), ['/', '']);
	assert.deepEqual(at('see /etc/ni|'), ['/etc/', 'ni']);
	assert.deepEqual(at('./|'), ['./', '']);
	assert.deepEqual(at('look at ./crates/core/src/li|'), ['./crates/core/src/', 'li']);
	assert.deepEqual(at('../other/RE|'), ['../other/', 'RE']);
	assert.deepEqual(at('../../|'), ['../../', '']);
	assert.deepEqual(at('~/notes/|'), ['~/notes/', '']);
	assert.deepEqual(at('first line\n./a|\nlast'), ['./', 'a']);
});

test('a word that starts with anything else is none, whatever slashes it holds', () => {
	for (const text of [
		'|',
		'readme|',
		'src/|',
		'src/lib/pa|',
		'and/or|',
		'.github/|',
		'...|',
		'.../|',
		'~|',
		'~me/|',
		'C:/|',
		'src/../|',
		'@/lib/|',
		'**/|',
		'src/**/|',
		'./src/ |',
		'https:/|',
		'https://example.com/a|',
		'(http://127.0.0.1:7850/x|',
		'// a comment|',
		'//|',
		'</di|'
	])
		assert.equal(at(text), null, text);
});

test('the name starts where its text does', () => {
	assert.deepEqual(pathAt('see ./src/ap', 12), { dir: './src/', name: 'ap', from: 10 });
	assert.deepEqual(pathAt('./a/on\\ ca', 10), { dir: './a/', name: 'on ca', from: 4 });
});

test('what stands around a path is not a part of it', () => {
	assert.deepEqual(at('`./src/a|`'), ['./src/', 'a']);
	assert.deepEqual(at('("/etc/a|")'), ['/etc/', 'a']);
	assert.deepEqual(at('[the app](./src/a|)'), ['./src/', 'a']);
	assert.deepEqual(at('--out=/tmp/|'), ['/tmp/', '']);
	assert.deepEqual(at('./src/a|, then'), ['./src/', 'a']);
	// a name may hold brackets of its own
	assert.deepEqual(at('./routes/(app)/[id]/+pa|'), ['./routes/(app)/[id]/', '+pa']);
});

test('in the middle of a word nothing is completed', () => {
	assert.equal(at('./src/a|pp.ts'), null);
	assert.equal(at('./src|/app.ts'), null);
});

test('a space in a name is written with its backslash and read without', () => {
	assert.deepEqual(at('./docs/on\\ call/ma|'), ['./docs/on call/', 'ma']);
	assert.equal(written({ name: 'on call.md', dir: false }), 'on\\ call.md');
	assert.equal(written({ name: 'src', dir: true }), 'src/');
});

test('names are offered in the order the machine cuts them in', () => {
	const entries = [
		{ name: '.env', dir: false },
		{ name: '.github', dir: true },
		{ name: 'README.md', dir: false },
		{ name: 'old-readme.txt', dir: false },
		{ name: 'ready', dir: true },
		{ name: 'src', dir: true }
	];
	const names = (typed: string) => rank(entries, typed).map((e) => e.name);
	assert.deepEqual(names(''), ['ready', 'src', 'old-readme.txt', 'README.md', '.github', '.env']);
	assert.deepEqual(names('rea'), ['ready', 'README.md', 'old-readme.txt']);
	assert.deepEqual(names('.g'), ['.github']);
	assert.deepEqual(names('nope'), []);
});

test('a file typed whole has nothing left to offer, a directory its slash', () => {
	const entries = [
		{ name: 'app.ts', dir: false },
		{ name: 'src', dir: true }
	];
	assert.deepEqual(rank(entries, 'app.ts'), []);
	assert.equal(rank(entries, 'src').length, 1);
	assert.equal(rank(entries, 'APP.ts').length, 1);
});
