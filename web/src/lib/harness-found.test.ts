import assert from 'node:assert/strict';
import { test } from 'node:test';
import type {
	HarnessApplies,
	HarnessEntry,
	HarnessFound,
	HarnessFoundCopy,
	HarnessStanding
} from './api/types.ts';
import {
	atEntry,
	copyState,
	entryKind,
	entryOf,
	foundHref,
	foundPath,
	foundPlace,
	foundPlaceKey,
	foundReach,
	foundReachLabel,
	foundState,
	fromText,
	importItem,
	importable,
	lyingAs,
	pathable,
	pathsNote,
	pickOf,
	pickProblem,
	replaces,
	resultText,
	sizeText,
	slug,
	suggestName,
	suggestPaths,
	takenNames
} from './harness-found.ts';

const absent: HarnessStanding = { is: 'absent' };
const stands = (is: 'same' | 'waiting' | 'differs', version = 3): HarnessStanding => ({
	is,
	entry: 7,
	name: 'storefront',
	version
});

const copy = (over: Partial<HarnessFoundCopy> = {}): HarnessFoundCopy => ({
	id: 11,
	machines: ['desk'],
	seen_at: 0,
	link: null,
	problem: null,
	files: 1,
	bytes: 120,
	lines: 9,
	applies: { when: 'always' },
	frontmatter: false,
	standing: absent,
	...over
});

/** An entry as far as the import's form reads one. */
const entry = (over: {
	id?: number;
	kind?: 'instruction' | 'skill';
	workspace?: string | null;
	name?: string;
	applies?: HarnessApplies;
	published?: boolean;
	removed?: boolean;
}): HarnessEntry => {
	const version = { version: 3, applies: over.applies ?? { when: 'always' } };
	const ws = over.workspace === undefined ? 'acme' : over.workspace;
	return {
		id: over.id ?? 7,
		kind: over.kind ?? 'instruction',
		scope: ws === null ? { at: 'everywhere' } : { at: 'workspace', workspace: ws },
		name: over.name ?? 'storefront',
		removed_at: over.removed ? 1 : null,
		published: over.published === false ? null : version,
		drafts: over.published === false ? [version] : []
	} as unknown as HarnessEntry;
};

const item = (over: Partial<HarnessFound> = {}): HarnessFound => ({
	scope: 'workspace',
	workspace: 'acme',
	project: null,
	kind: 'rule',
	path: '.claude/rules/storefront.md',
	name: 'storefront',
	copies: [copy()],
	...over
});

const global = item({
	scope: 'everywhere',
	workspace: null,
	kind: 'file',
	path: 'CLAUDE.md',
	name: null
});
const ofProject = item({ project: 'storefront', kind: 'file', path: 'CLAUDE.md', name: null });

test('an item is named by where it lies', () => {
	assert.equal(foundPath(global), '~/.claude/CLAUDE.md');
	assert.equal(foundPath(item()), 'acme/.claude/rules/storefront.md');
	assert.equal(foundPath(ofProject), 'acme/storefront/CLAUDE.md');
	assert.equal(foundPlace(global), 'Everywhere');
	assert.equal(foundPlace(item()), 'acme');
	assert.equal(foundPlace(ofProject), 'acme › storefront');
	assert.equal(foundPlaceKey(global), '*');
	assert.equal(foundPlaceKey(ofProject), 'acme');
	assert.equal(foundHref(copy()), '/harness/found/11');
	const from = {
		machines: ['desk', 'laptop'],
		workspace: 'acme',
		project: null,
		path: 'CLAUDE.md'
	};
	assert.equal(fromText(from), 'acme/CLAUDE.md on desk, laptop');
	assert.equal(fromText({ ...from, machines: [] }), 'acme/CLAUDE.md');
});

test('a file and a rule become instructions, a skill a skill', () => {
	assert.equal(entryKind('file'), 'instruction');
	assert.equal(entryKind('rule'), 'instruction');
	assert.equal(entryKind('skill'), 'skill');
});

test('an item reaches a place by where it lies', () => {
	assert.equal(foundReach(global, 'acme', null), 'everywhere');
	assert.equal(foundReach(global, 'acme', 'storefront'), 'everywhere');
	assert.equal(foundReach(item(), 'acme', null), 'workspace');
	assert.equal(foundReach(item(), 'acme', 'storefront'), 'workspace');
	assert.equal(foundReach(item(), 'personal', null), null);
	assert.equal(foundReach(ofProject, 'acme', null), 'project');
	assert.equal(foundReach(ofProject, 'acme', 'storefront'), 'project');
	assert.equal(foundReach(ofProject, 'acme', 'billing'), null);
	assert.equal(foundReachLabel(global, 'everywhere', 'acme', 'storefront'), 'Everywhere');
	assert.equal(foundReachLabel(item(), 'workspace', 'acme', 'storefront'), 'All of acme');
	assert.equal(foundReachLabel(ofProject, 'project', 'acme', null), 'Only storefront');
});

test("what lies in a workspace's root reaches a project as its paths say, as an entry does", () => {
	const globs = (...of: string[]) =>
		item({ copies: [copy({ applies: { when: 'paths', globs: of } })] });
	const billing = globs('billing/**');
	assert.equal(foundReach(billing, 'acme', 'storefront'), null);
	assert.equal(foundReach(billing, 'acme', 'billing'), 'project');
	assert.equal(foundReach(billing, 'acme', null), 'project');
	assert.equal(foundReachLabel(billing, 'project', 'acme', null), 'Only billing');
	const two = globs('billing/**', 'storefront/src/**');
	assert.equal(foundReach(two, 'acme', 'storefront'), 'workspace');
	assert.equal(foundReach(two, 'acme', 'docs'), null);
	assert.equal(foundReachLabel(two, 'workspace', 'acme', 'storefront'), 'Parts of acme');
	// NOTE: a project's own file is the project's whatever its paths say: Claude reads them from there
	const own = {
		...ofProject,
		copies: [copy({ applies: { when: 'paths', globs: ['billing/**'] } })]
	};
	assert.equal(foundReach(own, 'acme', 'storefront'), 'project');
	assert.equal(foundReachLabel(own, 'project', 'acme', 'storefront'), 'Only storefront');
	// NOTE: by the content most machines have, which is the first
	const split = item({
		copies: [copy({ applies: { when: 'paths', globs: ['billing/**'] } }), copy({ id: 12 })]
	});
	assert.equal(foundReach(split, 'acme', 'storefront'), null);
});

test('an item stands as its one copy does, or as split between machines', () => {
	assert.equal(foundState(item()), 'absent');
	assert.equal(foundState(item({ copies: [copy({ standing: stands('same') })] })), 'same');
	assert.equal(foundState(item({ copies: [copy({ problem: 'too large' })] })), 'unread');
	assert.equal(foundState(item({ copies: [copy(), copy({ id: 12 })] })), 'split');
	assert.equal(foundState(item({ copies: [] })), 'unread');
	// NOTE: a copy that was not read stands as differing to its entry; the panel says "not read"
	assert.equal(copyState(copy({ problem: 'too large', standing: stands('differs') })), 'unread');
});

test('an import takes what was read and the hub neither holds nor has waiting', () => {
	assert.equal(importable(copy()), true);
	assert.equal(importable(copy({ standing: stands('differs') })), true);
	assert.equal(importable(copy({ standing: stands('same') })), false);
	assert.equal(importable(copy({ standing: stands('waiting') })), false);
	assert.equal(importable(copy({ problem: 'not UTF-8' })), false);
});

test('a copy says what it holds', () => {
	assert.equal(sizeText(copy()), '9 lines');
	assert.equal(sizeText(copy({ lines: 1 })), '1 line');
	assert.equal(sizeText(copy({ files: 3, lines: 40 })), '40 lines · 3 files');
	assert.equal(sizeText(copy({ files: 2, lines: null })), '2 files');
	assert.equal(sizeText(copy({ lines: null })), '1 file');
	assert.equal(sizeText(copy({ problem: 'too large', lines: null })), 'not read');
});

test('a name the hub takes is made of any text', () => {
	assert.equal(slug('My Project'), 'my-project');
	assert.equal(slug('Žluťoučký kůň'), 'zlutoucky-kun');
	assert.equal(slug('.hidden'), 'hidden');
	assert.equal(slug('ends.'), 'ends');
	assert.equal(slug('…'), 'instruction');
	assert.equal(slug('', 'skill'), 'skill');
	assert.equal(slug('a'.repeat(80)).length, 64);
});

test("a file is proposed under its place's name, a rule and a skill under their own", () => {
	assert.equal(suggestName(item()), 'storefront');
	assert.equal(suggestName(global), 'global');
	assert.equal(suggestName(item({ kind: 'file', path: 'CLAUDE.md', name: null })), 'acme');
	assert.equal(suggestName(ofProject), 'storefront');
	assert.equal(suggestName({ ...ofProject, path: 'CLAUDE.local.md' }), 'storefront-local');
	assert.equal(suggestName({ ...ofProject, path: '.claude/CLAUDE.md' }), 'storefront-claude-dir');
	assert.equal(suggestName({ ...global, path: 'CLAUDE.local.md' }), 'global-local');
	// NOTE: a rule whose own name no entry can have gets one made of its file's
	assert.equal(suggestName(item({ path: '.claude/rules/My Rule.md', name: null })), 'my-rule');
	assert.equal(
		suggestName(item({ kind: 'skill', path: '.claude/skills/Übung', name: null })),
		'ubung'
	);
	const long = suggestName({ ...ofProject, project: 'p'.repeat(64), path: 'CLAUDE.local.md' });
	assert.equal(long.length, 64);
	assert.ok(long.endsWith('-local'));
	// NOTE: a rule in a directory under `rules` is named with it, as the hub names it
	const nested = item({ path: '.claude/rules/Api Docs/errors.md', name: null });
	assert.equal(suggestName(nested), 'api-docs-errors');
	const inHome = { ...global, kind: 'rule' as const, path: 'rules/My Rule.md' };
	assert.equal(suggestName(inHome), 'my-rule');
});

test('a name an entry has is not proposed for a file that is not that entry', () => {
	const style = item({ project: 'shop', path: '.claude/rules/style.md', name: 'style' });
	const entries = [
		entry({ name: 'style' }),
		entry({ id: 8, name: 'style', kind: 'skill' }),
		entry({ id: 9, name: 'global', workspace: null }),
		entry({ id: 10, name: 'style', workspace: 'personal' })
	];
	assert.deepEqual([...takenNames(entries, style)], ['style']);
	assert.deepEqual([...takenNames(entries, global)], ['global']);
	assert.equal(suggestName(style, takenNames(entries, style)), 'shop-style');
	assert.equal(suggestName(style, new Set(['style', 'shop-style'])), 'style-2');
	// NOTE: what lies in the root has no project to be named by
	assert.equal(suggestName({ ...style, project: null }, new Set(['style', 'style-2'])), 'style-3');
	assert.equal(suggestName(global, takenNames(entries, global)), 'global-2');
	// NOTE: a skill is called by its name, so another is the owner's to give
	const skill = { ...style, kind: 'skill' as const, path: '.claude/skills/style' };
	assert.equal(suggestName(skill, takenNames(entries, skill)), 'style');
	assert.equal(pickOf(style, copy(), entries).name, 'shop-style');
	// NOTE: a removed entry's name is free: what is imported under it brings the entry back
	const gone = [entry({ name: 'style', removed: true })];
	assert.deepEqual([...takenNames(gone, style)], []);
	assert.equal(pickOf(style, copy(), gone).name, 'style');
	assert.equal(pickProblem(pickOf(style, copy(), gone), [], gone), undefined);
});

test('a name that is another file on disk by where it lies is not proposed, and held back', () => {
	const root = item({ path: '.claude/rules/style.md', name: 'style' });
	const ofShop = item({ project: 'shop', path: '.claude/rules/style.md', name: 'style' });
	const nested = item({ path: '.claude/rules/api/errors.md', name: 'api-errors' });
	const flat = item({ path: '.claude/rules/api-errors.md', name: 'api-errors' });
	const user = item({
		scope: 'everywhere',
		workspace: null,
		path: 'rules/style.md',
		name: 'style'
	});
	const skill = item({ kind: 'skill', path: '.claude/skills/style', name: 'style' });
	const found = [root, ofShop, nested, flat, user, skill];
	// NOTE: where an entry is written: the root's or the Claude directory's, a rule directly under rules, a skill
	assert.deepEqual(
		found.map((one) => atEntry(one)),
		[true, false, false, true, true, true]
	);
	assert.equal(atEntry(global), false);
	assert.equal(lyingAs(found, ofShop, 'style'), root);
	assert.equal(lyingAs(found, nested, 'api-errors'), flat);
	// NOTE: the file itself, another kind, another scope and a file that lies elsewhere hold nothing
	assert.equal(lyingAs(found, root, 'style'), null);
	assert.equal(lyingAs(found, flat, 'api-errors'), null);
	assert.equal(lyingAs([skill, user, ofShop], ofShop, 'style'), null);
	assert.equal(lyingAs(found, flat, 'storefront'), null);
	assert.deepEqual([...takenNames([], ofShop, found)].sort(), ['api-errors', 'style']);
	assert.deepEqual([...takenNames([], root, found)], ['api-errors']);
	assert.equal(pickOf(ofShop, copy(), [], found).name, 'shop-style');
	assert.equal(pickOf(nested, copy(), [], found).name, 'api-errors-2');
	assert.equal(pickOf(root, copy(), [], found).name, 'style');
	assert.match(
		pickProblem({ ...pickOf(ofShop, copy()), name: 'style' }, [], [], found) ?? '',
		/^acme\/\.claude\/rules\/style\.md lies where “style” is written.*another name/
	);
	assert.equal(pickProblem(pickOf(ofShop, copy(), [], found), [], [], found), undefined);
	assert.equal(pickProblem(pickOf(root, copy(), [], found), [], [], found), undefined);
	// NOTE: a draft of the entry a copy belongs to has that entry's name, whatever lies on disk
	const ofStyle: HarnessStanding = { is: 'differs', entry: 7, name: 'style', version: 3 };
	const draft = pickOf(ofShop, copy({ standing: ofStyle }), [], found);
	assert.equal(draft.name, 'style');
	assert.equal(pickProblem(draft, [], [], found), undefined);
});

test("a project's own file or rule without a frontmatter takes the project as its paths", () => {
	assert.equal(pathable(ofProject, copy()), true);
	assert.deepEqual(suggestPaths(ofProject, copy()), ['storefront/**']);
	assert.equal(suggestPaths(item(), copy()), null);
	assert.equal(suggestPaths(global, copy()), null);
	// NOTE: a frontmatter without `paths` reads `always` too: the hub takes such a text as it is
	const described = copy({ frontmatter: true });
	assert.equal(pathable(ofProject, described), false);
	assert.equal(suggestPaths(ofProject, described), null);
	assert.match(pathsNote(ofProject, described) ?? '', /frontmatter of its own/);
	const scoped = copy({ frontmatter: true, applies: { when: 'paths', globs: ['src/**'] } });
	assert.equal(suggestPaths(ofProject, scoped), null);
	assert.match(pathsNote(ofProject, scoped) ?? '', /put storefront\/ before each/);
	assert.equal(pathable({ ...ofProject, kind: 'skill' }, copy()), false);
	assert.match(pathsNote({ ...ofProject, kind: 'skill' }, copy()) ?? '', /whole workspace's/);
	assert.equal(pathable(ofProject, copy({ problem: 'too large' })), false);
	assert.equal(pathsNote(ofProject, copy()), null);
	assert.equal(pathsNote(item(), scoped), null);
	// NOTE: a directory whose name is no plain first part of a glob takes paths, with none proposed
	const odd = { ...ofProject, project: 'a,b {x}' };
	assert.equal(pathable(odd, copy()), true);
	assert.equal(suggestPaths(odd, copy()), null);
});

test('the form starts from the entry a copy belongs to, or from a proposal', () => {
	const fresh = pickOf(ofProject, copy());
	assert.equal(fresh.name, 'storefront');
	assert.equal(fresh.paths, 'storefront/**');
	const differs = copy({ standing: stands('differs') });
	const known = pickOf(item({ name: 'other' }), differs);
	assert.equal(known.name, 'storefront');
	assert.equal(known.paths, '');
	// NOTE: a draft of an entry keeps the paths the entry has: the text changes, not where it applies
	const kept = entry({ applies: { when: 'paths', globs: ['storefront/src/**', 'docs/*.md'] } });
	assert.equal(entryOf(differs, [kept]), kept);
	assert.equal(entryOf(differs, [entry({ id: 99 })]), null);
	assert.equal(entryOf(copy(), [kept]), null);
	assert.equal(pickOf(ofProject, differs, [kept]).paths, 'storefront/src/**, docs/*.md');
	assert.equal(pickOf(ofProject, differs, [entry({})]).paths, '');
	// NOTE: without the entries, and for an entry not among them, the proposal
	assert.equal(pickOf(ofProject, differs).paths, 'storefront/**');
	assert.equal(pickOf(ofProject, differs, [entry({ id: 99 })]).paths, 'storefront/**');
	// NOTE: and for an entry that says nothing yet: every version of it rejected or withdrawn
	const bare = { ...entry({}), published: null, drafts: [] } as HarnessEntry;
	assert.equal(pickOf(ofProject, differs, [bare]).paths, 'storefront/**');
	assert.equal(pickOf(ofProject, copy({ ...differs, frontmatter: true }), [kept]).paths, '');
});

test('a pick is held back for a name the hub would not take, or one taken in the same import', () => {
	const one = pickOf(item(), copy());
	assert.equal(pickProblem(one), undefined);
	assert.match(pickProblem({ ...one, name: 'Bad Name' }) ?? '', /lower-case/);
	assert.match(pickProblem({ ...one, name: '' }) ?? '', /lower-case/);
	const twin = pickOf(item({ kind: 'file', path: 'CLAUDE.md', name: null }), copy({ id: 12 }));
	assert.match(pickProblem({ ...twin, name: 'storefront' }, [one]) ?? '', /“storefront” already/);
	// NOTE: an instruction and a skill of one name are two entries, and so are two workspaces' ones
	const skill = pickOf(
		item({ kind: 'skill', path: '.claude/skills/storefront' }),
		copy({ id: 13 })
	);
	assert.equal(pickProblem(skill, [one]), undefined);
	const elsewhere = pickOf(item({ workspace: 'personal' }), copy({ id: 14 }));
	assert.equal(pickProblem(elsewhere, [one]), undefined);
	// NOTE: two that become drafts of one entry are held back too, and say so
	const draft = pickOf(item(), copy({ id: 15, standing: stands('differs') }));
	const again = pickOf(ofProject, copy({ id: 16, standing: stands('differs') }));
	assert.match(pickProblem(again, [draft]) ?? '', /becomes “storefront” already/);
});

test('a new entry under a name the hub has is held back, a draft of that entry is not', () => {
	const entries = [entry({}), entry({ id: 8, name: 'global', workspace: null })];
	const fresh = pickOf(item(), copy());
	assert.match(
		pickProblem(fresh, [], entries) ?? '',
		/The hub has an instruction “storefront” for acme already.*another name/
	);
	assert.equal(pickProblem({ ...fresh, name: 'storefront-2' }, [], entries), undefined);
	assert.equal(pickProblem(fresh, [], null), undefined);
	const home = pickOf(global, copy());
	assert.match(pickProblem(home, [], entries) ?? '', /“global” for everywhere already/);
	const skill = pickOf(item({ kind: 'skill', path: '.claude/skills/storefront' }), copy());
	assert.match(
		pickProblem(skill, [], [entry({ kind: 'skill' })]) ?? '',
		/a skill “storefront” for acme already.*name: line/
	);
	const draft = pickOf(item(), copy({ standing: stands('differs') }));
	assert.equal(pickProblem(draft, [], entries), undefined);
});

test('the hub is asked for a name only for a new entry, and told what a publish replaces', () => {
	assert.deepEqual(importItem(pickOf(item(), copy()), []), { found: 11, name: 'storefront' });
	assert.deepEqual(importItem(pickOf(ofProject, copy()), ['storefront/**']), {
		found: 11,
		name: 'storefront',
		paths: ['storefront/**']
	});
	assert.deepEqual(importItem(pickOf(item(), copy({ standing: stands('differs', 5) })), []), {
		found: 11,
		over: 5
	});
	// NOTE: a draft of an entry takes the form's paths as a new entry does
	const draft = pickOf(ofProject, copy({ standing: stands('differs', 5) }));
	assert.deepEqual(importItem(draft, ['storefront/**']), {
		found: 11,
		paths: ['storefront/**'],
		over: 5
	});
	// NOTE: nothing the form does not show is sent: no paths for what takes none
	const fronted = pickOf(ofProject, copy({ frontmatter: true }));
	assert.deepEqual(importItem(fronted, ['storefront/**']), { found: 11, name: 'storefront' });
	assert.deepEqual(importItem(pickOf(item(), copy()), ['docs/**']), {
		found: 11,
		name: 'storefront'
	});
});

test('a publish in the same step replaces only what is published', () => {
	const differs = copy({ standing: stands('differs') });
	assert.equal(replaces(differs, [entry({})]), true);
	assert.equal(replaces(differs, [entry({ published: false })]), false);
	assert.equal(replaces(differs, [entry({ removed: true })]), false);
	assert.equal(replaces(copy(), [entry({})]), false);
	// NOTE: without the entries a copy that differs is taken to replace; among them and not found, not
	assert.equal(replaces(differs, null), true);
	assert.equal(replaces(differs, []), false);
});

test('what came of an item is said in words', () => {
	assert.deepEqual(resultText({ found: 11, entry: 7, version: 2, published: true }, 'storefront'), {
		ok: true,
		text: 'Published as version 2 of “storefront”.'
	});
	assert.deepEqual(
		resultText({ found: 11, entry: 7, version: 2, published: false }, 'storefront'),
		{
			ok: true,
			text: 'A draft now, version 2 of “storefront”.'
		}
	);
	const kept = resultText(
		{
			found: 11,
			entry: 7,
			version: 2,
			published: false,
			refused: { status: 409, why: 'version 4 is published now' }
		},
		'storefront'
	);
	assert.equal(kept.ok, false);
	assert.match(kept.text, /Kept as a draft, version 2 of “storefront”; not published: version 4/);
	const none = resultText({ found: 11, refused: { status: 422, why: 'no such name' } }, 'x');
	assert.deepEqual(none, { ok: false, text: 'Not imported: no such name.' });
	assert.deepEqual(resultText({ found: 11 }, 'x'), { ok: false, text: 'Not imported.' });
});
