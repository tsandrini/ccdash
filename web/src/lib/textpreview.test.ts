import assert from 'node:assert/strict';
import { test } from 'node:test';
import { previewHtml } from './textpreview.ts';

test('markdown is rendered, and a frontmatter is shown as a block of its own', () => {
	const html = previewHtml('---\npaths:\n  - "src/**"\n---\n\n# Tests\n\n- one\n');
	assert.match(
		html,
		/<pre><code class="language-yaml">paths:\n {2}- &quot;src\/\*\*&quot;\n<\/code><\/pre>/
	);
	assert.match(html, /<h1>Tests<\/h1>/);
	assert.match(html, /<li>one<\/li>/);
	assert.doesNotMatch(html, /<hr>/);
	// CR LF, and a text that is nothing but its frontmatter
	assert.match(previewHtml('---\r\nname: x\r\n---\r\nBody\r\n'), /language-yaml">name: x\n/);
	assert.match(previewHtml('---\nname: x\n---'), /language-yaml">name: x\n/);
	// a rule further down is a rule
	assert.match(previewHtml('One\n\n---\n\nTwo\n'), /<hr>/);
});

test('raw HTML of the text is written out, never set', () => {
	for (const raw of [
		'<style>body { display: none }</style>',
		'<form action="https://elsewhere.example"><input name="token"></form>',
		'<img src="https://elsewhere.example/seen.png" onerror="alert(1)">',
		'<script>alert(1)</script>',
		'<iframe src="https://elsewhere.example"></iframe>'
	]) {
		const html = previewHtml(`Before\n\n${raw}\n\nAfter with <b onclick="x()">inline</b>\n`);
		assert.doesNotMatch(html, /<(style|form|input|img|script|iframe|b)\b/, raw);
		assert.match(html, /&lt;/, raw);
	}
});

test('a picture is its words and nothing is fetched', () => {
	const html = previewHtml('![the plan](https://elsewhere.example/plan.png)\n');
	assert.doesNotMatch(html, /<img/);
	assert.match(html, /\[picture: the plan\]/);
	assert.match(previewHtml('![](https://elsewhere.example/p.png)'), /\[picture: https:/);
});

test('a link leads to the web, a mail address or the panel, else nowhere', () => {
	const href = (target: string) => /href="([^"]*)"/.exec(previewHtml(`[x](${target})`))?.[1];
	assert.equal(href('https://example.org/a'), 'https://example.org/a');
	assert.equal(href('mailto:a@example.org'), 'mailto:a@example.org');
	assert.equal(href('/harness/2'), '/harness/2');
	assert.equal(href('#top'), '#top');
	assert.equal(href('javascript:alert(1)'), '#');
	assert.equal(href('JaVaScRiPt:alert(1)'), '#');
	assert.equal(href('data:text/html,x'), '#');
	assert.equal(href('//elsewhere.example/x'), '#');
	assert.equal(href('vbscript:x'), '#');
});
