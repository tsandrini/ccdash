// The web addresses of a prompt: where one starts and where it ends.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { linkRuns } from './addresses.ts';

const linked = (text: string) => linkRuns(text).flatMap((run) => run.href ?? []);

test('an address is cut out, the rest stays as it was written', () => {
	assert.deepEqual(linkRuns('see https://a.example/x?y=1#z.\n  And'), [
		{ text: 'see ' },
		{ text: 'https://a.example/x?y=1#z', href: 'https://a.example/x?y=1#z' },
		{ text: '.\n  And' }
	]);
	assert.deepEqual(linkRuns('no address'), [{ text: 'no address' }]);
	assert.deepEqual(linkRuns(''), []);
});

// The cases of crates/core/src/markdown/tests.rs.
test('an address ends before the sentence does', () => {
	for (const [text, url] of [
		['(see https://a.example/x).', 'https://a.example/x'],
		['https://a.example/x_(y)', 'https://a.example/x_(y)'],
		['(https://a.example/x_(y))', 'https://a.example/x_(y)'],
		['[https://a.example]', 'https://a.example'],
		['[text](https://a.example)', 'https://a.example'],
		['https://a.example, and', 'https://a.example'],
		['"https://a.example/"', 'https://a.example/'],
		['`https://a.example/`', 'https://a.example/'],
		['*https://a.example/*!', 'https://a.example/'],
		['&lt;https://a.example&gt;', 'https://a.example'],
		['https://a.example/x; y', 'https://a.example/x'],
		['„https://a.example/x…”', 'https://a.example/x'],
		['https://a.example/pkg/__init__.py', 'https://a.example/pkg/__init__.py'],
		['https://cs.example/wiki/Příklad', 'https://cs.example/wiki/Příklad'],
		['HTTP://localhost:5173', 'HTTP://localhost:5173']
	])
		assert.deepEqual(linked(text), [url], text);
});

test('what is no address stays text', () => {
	for (const text of [
		'https://',
		'https:// x',
		'https://.',
		'xhttps://a.example',
		'ftp://a.example',
		'javascript://a.example',
		'://a.example',
		'https://<host>/x',
		'http://[::1]:80/x'
	])
		assert.deepEqual(linkRuns(text), [{ text }], text);
});

test('nothing of a text is lost or doubled', () => {
	for (const text of [
		'a https://a.example,https://b.example; c',
		`https://a.example${')'.repeat(50_000)}`
	])
		assert.equal(
			linkRuns(text)
				.map((run) => run.text)
				.join(''),
			text
		);
});
