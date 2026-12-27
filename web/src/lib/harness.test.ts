import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { HarnessEntry, HarnessEvent, HarnessOrigin, HarnessVersion } from './api/types.ts';
import {
	appliesOf,
	baseOf,
	behindText,
	bytesOf,
	eventText,
	fromBeforeRemoval,
	globsOf,
	isStale,
	langOf,
	leading,
	lineEnds,
	mainFile,
	newHref,
	placeOf,
	projectFor,
	projectOf,
	publishPlan,
	reachLabel,
	reachOf,
	refusalText,
	sameFiles,
	scopeLabel,
	standing,
	starter,
	textFile,
	validName,
	whenText,
	whoOf
} from './harness.ts';

const panel = (detail: string | null = 'Phone', token: number | null = 3): HarnessOrigin => ({
	kind: 'panel',
	detail,
	token
});

const version = (n: number, over: Partial<HarnessVersion> = {}): HarnessVersion => ({
	version: n,
	state: 'draft',
	base: null,
	origin: panel(),
	note: '',
	bytes: 10,
	lines: 1,
	files: 1,
	applies: { when: 'always' },
	found: null,
	merged: null,
	created_at: 1000 * n,
	decided_at: null,
	decided_by: null,
	...over
});

const entry = (over: Partial<HarnessEntry> = {}): HarnessEntry => ({
	id: 1,
	kind: 'instruction',
	scope: { at: 'everywhere' },
	name: 'commits',
	created_at: 0,
	updated_at: 0,
	removed_at: null,
	removed_by: null,
	published: null,
	drafts: [],
	...over
});

test('an entry is found where Claude Code looks for its kind and scope', () => {
	assert.equal(placeOf(entry()), '~/.claude/rules/commits.md');
	assert.equal(placeOf(entry({ kind: 'skill', name: 'release' })), '~/.claude/skills/release/');
	assert.equal(
		placeOf(entry({ scope: { at: 'workspace', workspace: 'acme' } })),
		'acme/.claude/rules/commits.md'
	);
	assert.equal(mainFile('instruction', 'commits'), 'commits.md');
	assert.equal(mainFile('skill', 'release'), 'SKILL.md');
	assert.equal(scopeLabel({ at: 'everywhere' }), 'Everywhere');
	assert.equal(scopeLabel({ at: 'workspace', workspace: 'acme' }), 'acme');
});

test('an entry stands as removed before anything else, then by its published version', () => {
	assert.equal(standing(entry()), 'unpublished');
	assert.equal(standing(entry({ published: version(1, { state: 'published' }) })), 'published');
	assert.equal(
		standing(entry({ published: version(1, { state: 'published' }), removed_at: 5 })),
		'removed'
	);
});

test('who made something is said by what is known of them', () => {
	assert.equal(whoOf(panel()), 'Phone');
	assert.equal(whoOf(panel(null, 3)), 'device 3');
	assert.equal(whoOf(panel(null, null)), 'the panel');
	assert.equal(
		whoOf({ kind: 'session', detail: '2b9d5f3a-7c1e-4a4b-c8d2-0f6e3b9a7d19', token: null }),
		'session 2b9d5f3a'
	);
	assert.equal(whoOf({ kind: 'machine', detail: 'desk', token: null }), 'changed on desk');
	assert.equal(whoOf({ kind: 'builtin', detail: null, token: null }), 'ccdash');
	assert.equal(whoOf(null), 'nobody');
});

test('a draft is stale when another version is published than it was made from', () => {
	const published = version(3, { state: 'published' });
	assert.equal(isStale(version(4, { base: 3 }), entry({ published })), false);
	assert.equal(isStale(version(4, { base: 2 }), entry({ published })), true);
	assert.equal(isStale(version(4, { base: null }), entry({ published })), true);
	assert.equal(isStale(version(1, { base: null }), entry()), false);
	// only a draft is ever stale
	assert.equal(isStale(version(2, { base: 1, state: 'rejected' }), entry({ published })), false);
});

test('a plain publish asks for nothing and says what it replaces', () => {
	const plan = publishPlan(
		version(4, { base: 3 }),
		entry({ published: version(3, { state: 'published' }) })
	);
	assert.deepEqual(plan.body, { over: null, back: false });
	assert.deepEqual(plan.says, ['Version 4 replaces version 3 of “commits”.']);
	assert.equal(plan.care, false);
	assert.equal(plan.label, 'Publish');
	const first = publishPlan(version(1), entry());
	assert.deepEqual(first.body, { over: null, back: false });
	assert.match(first.says[0], /first published version/);
});

test('a stale publish names the version it goes over and says what is lost', () => {
	const plan = publishPlan(
		version(4, { base: 2 }),
		entry({ published: version(3, { state: 'published' }) })
	);
	assert.deepEqual(plan.body, { over: 3, back: false });
	assert.equal(plan.care, true);
	assert.equal(plan.label, 'Publish over version 3');
	assert.match(plan.says[1], /made from version 2, and version 3 was published since/);
});

test('a draft from before a removal is published only as bringing the entry back', () => {
	const removed = entry({ published: version(1, { state: 'published' }), removed_at: 5000 });
	const before = version(2, { base: 1, created_at: 4000 });
	const after = version(3, { base: 1, created_at: 6000 });
	assert.equal(fromBeforeRemoval(before, removed), true);
	assert.equal(fromBeforeRemoval(after, removed), false);
	assert.equal(fromBeforeRemoval(version(2, { created_at: 5000 }), removed), true);
	assert.deepEqual(publishPlan(before, removed).body, { over: null, back: true });
	assert.match(publishPlan(before, removed).says[0], /removed after this draft was made/);
	assert.deepEqual(publishPlan(after, removed).body, { over: null, back: false });
	assert.equal(publishPlan(after, removed).care, true);
	// the button says what the plan sends, whatever the entry has become since
	assert.equal(publishPlan(before, removed).label, 'Publish and bring it back');
	assert.equal(publishPlan(after, removed).label, 'Publish and bring it back');
});

test('a draft made from a text names what that text was made from', () => {
	assert.equal(baseOf(null), null);
	// the published version, or one that was: the version itself
	assert.equal(baseOf(version(4, { state: 'published', base: 2 })), 4);
	assert.equal(baseOf(version(2, { state: 'replaced', base: 1 })), 2);
	// a draft edited further stays behind where it was behind
	assert.equal(baseOf(version(5, { state: 'draft', base: 3 })), 3);
	assert.equal(baseOf(version(5, { state: 'rejected', base: 3 })), 3);
	assert.equal(baseOf(version(5, { state: 'withdrawn', base: null })), null);
	const published = entry({ published: version(4, { state: 'published' }) });
	assert.equal(isStale(version(6, { base: baseOf(version(5, { base: 3 })) }), published), true);
});

test('a line of the log reads as what happened', () => {
	const event = (over: Partial<HarnessEvent>): HarnessEvent => ({
		at: 0,
		what: 'draft',
		version: 2,
		from: null,
		replaced: null,
		over: false,
		back: false,
		found: null,
		by: panel(),
		...over
	});
	assert.equal(eventText(event({})), 'version 2 drafted');
	assert.equal(
		eventText(event({ what: 'restored', version: 5, from: 2 })),
		'version 5 drafted from version 2 as it was'
	);
	assert.equal(
		eventText(event({ what: 'published', version: 4, replaced: 3, over: true, back: true })),
		'version 4 published, replacing version 3, over a newer version than it was made from, which brought the entry back'
	);
	assert.equal(eventText(event({ what: 'removed', version: null })), 'removed');
});

test('a new entry starts from a text the hub takes', () => {
	assert.deepEqual(starter('instruction', 'commits'), [textFile('commits.md', '# commits\n\n')]);
	assert.equal(
		starter('instruction', 'api', 'src/api/**, *.proto')[0].content,
		'---\npaths:\n  - "src/api/**"\n  - "*.proto"\n---\n\n# api\n\n'
	);
	const [skill] = starter('skill', 'release');
	assert.equal(skill.path, 'SKILL.md');
	assert.match(skill.content, /^---\nname: release\ndescription: \n---\n/);
});

test('the form takes the names the hub\u2019s pattern takes; the names the hub keeps are the hub\u2019s to refuse', () => {
	for (const good of ['commits', 'a', 'rust-2024', 'v1.2_x', '9lives']) {
		assert.equal(validName(good), true, good);
	}
	for (const bad of ['', 'Commits', '-x', '.x', 'x.', 'a b', 'a/b', 'x'.repeat(65)]) {
		assert.equal(validName(bad), false, bad);
	}
	// NOTE: refused by the hub with a sentence, not here
	for (const kept of ['synced', 'con', 'com1']) assert.equal(validName(kept), true, kept);
});

test('globs are told apart at the commas that are not a glob\u2019s own', () => {
	assert.deepEqual(globsOf('src/api/**, *.proto'), ['src/api/**', '*.proto']);
	assert.deepEqual(globsOf('src/**/*.{ts,tsx}, docs/**'), ['src/**/*.{ts,tsx}', 'docs/**']);
	assert.deepEqual(globsOf(' , '), []);
	assert.equal(
		starter('instruction', 'web', 'src/**/*.{ts,tsx}')[0].content,
		'---\npaths:\n  - "src/**/*.{ts,tsx}"\n---\n\n# web\n\n'
	);
});

test('a text\u2019s line ends are of one kind or said to be mixed', () => {
	assert.equal(lineEnds(''), 'lf');
	assert.equal(lineEnds('a\nb\n'), 'lf');
	assert.equal(lineEnds('a\r\nb\r\n'), 'crlf');
	assert.equal(lineEnds('a\r\nb'), 'crlf');
	assert.equal(lineEnds('a\r\nb\n'), 'mixed');
	assert.equal(lineEnds('a\rb\n'), 'mixed');
	assert.equal(lineEnds('a\rb'), 'mixed');
});

test('a body too large says so in the panel\u2019s words, any other refusal in the hub\u2019s', () => {
	const tooLarge = Object.assign(new Error('<html>413 Request Entity Too Large</html>'), {
		status: 413
	});
	assert.match(refusalText(tooLarge), /more than the hub takes in one request/);
	const refused = Object.assign(new Error('a name is lower-case'), { status: 422 });
	assert.equal(refusalText(refused), 'a name is lower-case');
});

test('two lists of files are the same by path, content and the bit to run', () => {
	const a = [textFile('SKILL.md', 'x'), textFile('run.sh', 'y', true)];
	assert.equal(sameFiles(a, [...a].reverse()), true);
	assert.equal(sameFiles(a, [a[0]]), false);
	assert.equal(sameFiles(a, [a[0], textFile('run.sh', 'y')]), false);
	assert.equal(sameFiles(a, [a[0], textFile('run.sh', 'z', true)]), false);
	assert.equal(sameFiles(a, [a[0], textFile('other.sh', 'y', true)]), false);
	// the same letters as text and as what a base64 holds are two files
	assert.equal(sameFiles(a, [a[0], { ...a[1], encoding: 'base64' }]), false);
});

test('a file is coloured by its name and measured in bytes', () => {
	assert.equal(langOf('SKILL.md'), 'markdown');
	assert.equal(langOf('scripts/run.sh'), 'sh');
	assert.equal(langOf('LICENSE'), null);
	assert.equal(bytesOf(textFile('a.md', 'žluť')), 6);
	assert.equal(
		bytesOf({ path: 'a.bin', content: 'AAECAwT/', encoding: 'base64', executable: false }),
		6
	);
});

test('a skill starts with its paths in the frontmatter too', () => {
	assert.equal(
		starter('skill', 'release', 'storefront/**')[0].content,
		'---\nname: release\ndescription: \npaths:\n  - "storefront/**"\n---\n\n# release\n\n'
	);
});

const acme = (globs?: string[], over: Partial<HarnessEntry> = {}): HarnessEntry =>
	entry({
		scope: { at: 'workspace', workspace: 'acme' },
		published: version(1, {
			state: 'published',
			applies: globs ? { when: 'paths', globs } : { when: 'always' }
		}),
		...over
	});

test('an entry says what it is by its published version, else by its newest draft', () => {
	const drafts = [version(2), version(4, { applies: { when: 'unread' } }), version(3)];
	assert.equal(leading(entry({ drafts }))?.version, 4);
	assert.deepEqual(appliesOf(entry({ drafts })), { when: 'unread' });
	assert.equal(
		leading(entry({ drafts, published: version(1, { state: 'published' }) }))?.version,
		1
	);
	assert.equal(leading(entry()), null);
	assert.deepEqual(appliesOf(entry()), { when: 'always' });
});

test('globs that all lie in one directory under the root name a project', () => {
	assert.equal(projectOf(['storefront/**']), 'storefront');
	assert.equal(
		projectOf(['storefront/**', './storefront/tests/*.ts', '/storefront/x']),
		'storefront'
	);
	assert.equal(projectOf(['storefront/**', 'docs/**']), null);
	assert.equal(projectOf(['**/*.ts']), null);
	assert.equal(projectOf(['*/src/**']), null);
	assert.equal(projectOf(['{storefront,docs}/**']), null);
	assert.equal(projectOf(['README.md']), null);
	assert.equal(projectOf([]), null);
	// a step out of the root, or in place, names no project
	assert.equal(projectOf(['../storefront/**']), null);
	assert.equal(projectOf(['././storefront/**']), 'storefront');
	assert.equal(projectOf(['./../x/**']), null);
});

test('on a project\u2019s page an entry is the project\u2019s own, the workspace\u2019s, everywhere\u2019s, or not there', () => {
	assert.equal(reachOf(acme(['storefront/**']), 'acme', 'storefront'), 'project');
	assert.equal(reachOf(acme(['storefront/**']), 'acme', 'billing'), null);
	assert.equal(reachOf(acme(), 'acme', 'storefront'), 'workspace');
	assert.equal(reachOf(acme(['storefront/**', 'billing/**']), 'acme', 'billing'), 'workspace');
	assert.equal(reachOf(acme(['storefront/**', 'billing/**']), 'acme', 'docs'), null);
	assert.equal(reachOf(acme(['**/*.ts']), 'acme', 'docs'), 'workspace');
	assert.equal(reachOf(acme(['*.md']), 'acme', 'docs'), null);
	assert.equal(reachOf(acme(['../docs/**']), 'acme', 'docs'), null);
	// what the hub does not read is shown, not dropped
	const unread = acme(undefined, { published: version(1, { applies: { when: 'unread' } }) });
	assert.equal(reachOf(unread, 'acme', 'docs'), 'workspace');
	assert.equal(reachOf(acme(['storefront/**']), 'personal', 'storefront'), null);
	assert.equal(reachOf(entry(), 'acme', 'storefront'), 'everywhere');
});

test('on a workspace\u2019s page an entry is the workspace\u2019s, one project\u2019s, or everywhere\u2019s', () => {
	assert.equal(reachOf(acme(), 'acme', null), 'workspace');
	assert.equal(reachOf(acme(['storefront/**']), 'acme', null), 'project');
	assert.equal(reachOf(acme(['storefront/**', 'billing/**']), 'acme', null), 'workspace');
	assert.equal(reachOf(entry(), 'acme', null), 'everywhere');
	assert.equal(reachOf(acme(), 'personal', null), null);
	assert.equal(projectFor(acme(['storefront/**'])), 'storefront');
	assert.equal(projectFor(acme()), null);
	// an entry for everywhere matches its globs from wherever a session starts
	assert.equal(
		projectFor(entry({ published: version(1, { applies: { when: 'paths', globs: ['src/**'] } }) })),
		null
	);
});

test('when Claude has a text is said in words, and a new entry\u2019s form takes what is known', () => {
	assert.equal(whenText({ when: 'always' }), 'always');
	assert.equal(whenText({ when: 'paths', globs: ['a/**', 'b/*.md'] }), 'touching a/**, b/*.md');
	assert.equal(whenText({ when: 'unread' }), 'when, is not known');
	const globs = { when: 'paths' as const, globs: ['a/**', 'b/**'] };
	assert.equal(reachLabel('project', globs, 'acme', 'storefront'), 'Only storefront');
	assert.equal(reachLabel('workspace', { when: 'always' }, 'acme', null), 'All of acme');
	assert.equal(reachLabel('workspace', globs, 'acme', 'a'), 'Parts of acme');
	assert.equal(reachLabel('workspace', { when: 'unread' }, 'acme', null), 'All of acme');
	assert.equal(reachLabel('everywhere', globs, 'acme', null), 'Everywhere');
	assert.equal(newHref({}), '/harness/new');
	assert.equal(
		newHref({ kind: 'skill', ws: 'acme', project: 'storefront' }),
		'/harness/new?kind=skill&at=acme&project=storefront'
	);
	assert.equal(newHref({ ws: 'acme', project: null }), '/harness/new?at=acme');
});

test('a draft that was not merged says where it clashes, or that it says nothing new', () => {
	const why = { version: 3, clashes: ['SKILL.md', 'a.sh'], nothing_new: false, refused: null };
	assert.match(behindText(why), /the same lines of SKILL\.md, a\.sh/);
	assert.match(behindText({ ...why, clashes: [], nothing_new: true }), /already: reject it/);
	assert.match(behindText({ ...why, clashes: [], refused: 'too many files' }), /too many files\./);
	assert.equal(behindText({ ...why, clashes: [] }), '');
	assert.equal(behindText(undefined), '');
});
