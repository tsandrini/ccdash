// What the machines found on disk of the files Claude Code reads (the
// Harness area's "On disk"): how the panel names an item and its place,
// how a copy stands to the hub's entries, and what an import of it asks
// of the hub. Plain functions; the tests are beside.

import type {
	HarnessApplies,
	HarnessEntry,
	HarnessFound,
	HarnessFoundCopy,
	HarnessFoundFrom,
	HarnessFoundKind,
	HarnessImportItem,
	HarnessImportResult
} from './api/types';
import {
	EVERYWHERE,
	KIND_LABEL,
	leading,
	projectOf,
	reachLabel,
	reachWithin,
	validName,
	type Reach
} from './harness.ts';

export const FOUND_KIND_LABEL: Record<HarnessFoundKind, string> = {
	file: 'Instruction file',
	rule: 'Rule',
	skill: 'Skill'
};

/** What an entry made of a found item is: a file and a rule are instructions. */
export const entryKind = (kind: HarnessFoundKind): 'instruction' | 'skill' =>
	kind === 'skill' ? 'skill' : 'instruction';

/** The directory an item's path starts from, as a person names it. */
export const foundRoot = (item: Pick<HarnessFound, 'workspace' | 'project'>): string =>
	item.workspace === null
		? '~/.claude'
		: item.project === null
			? item.workspace
			: `${item.workspace}/${item.project}`;

/**
 * Where an item lies, from its machine's home or its workspace's name.
 *
 * @example
 * foundPath({ workspace: null, project: null, path: 'CLAUDE.md' }) // '~/.claude/CLAUDE.md'
 * foundPath({ workspace: 'acme', project: 'storefront', path: 'CLAUDE.md' }) // 'acme/storefront/CLAUDE.md'
 */
export const foundPath = (item: Pick<HarnessFound, 'workspace' | 'project' | 'path'>): string =>
	`${foundRoot(item)}/${item.path}`;

/**
 * Where an imported version came from, in a few words.
 *
 * @example
 * fromText({ machines: ['desk'], workspace: null, project: null, path: 'CLAUDE.md', … }) // '~/.claude/CLAUDE.md on desk'
 */
export const fromText = (
	from: Pick<HarnessFoundFrom, 'machines' | 'workspace' | 'project' | 'path'>
): string =>
	from.machines.length ? `${foundPath(from)} on ${from.machines.join(', ')}` : foundPath(from);

/** Whose an item is, in a word or two. */
export const foundPlace = (item: Pick<HarnessFound, 'workspace' | 'project'>): string =>
	item.workspace === null
		? 'Everywhere'
		: item.project === null
			? item.workspace
			: `${item.workspace} › ${item.project}`;

/** The same for a filter's value and a sort: a workspace's name, or `EVERYWHERE`. */
export const foundPlaceKey = (item: Pick<HarnessFound, 'workspace'>): string =>
	item.workspace ?? EVERYWHERE;

/** A found item with the one content that says when Claude has it: the
 * one most machines have. */
type Reaching = Pick<HarnessFound, 'workspace' | 'project'> & {
	copies: Pick<HarnessFoundCopy, 'applies'>[];
};

/** When Claude has what lies in a workspace's root, by its `paths`: a
 * project's own files are that project's whatever theirs say, since
 * Claude reads those from the project. */
const rootApplies = (item: Reaching): HarnessApplies =>
	item.project === null ? (item.copies[0]?.applies ?? { when: 'always' }) : { when: 'always' };

/**
 * How a found item reaches a place, which is a workspace or one project
 * of it; null when it does not. A project's own files are that project's;
 * what lies in the workspace's root reaches as an entry with its `paths`
 * does (`reachOf`): a root's rule for another project alone is not this
 * project's.
 */
export function foundReach(item: Reaching, ws: string, project: string | null): Reach | null {
	if (item.workspace === null) return 'everywhere';
	if (item.workspace !== ws) return null;
	if (item.project !== null) return project === null || project === item.project ? 'project' : null;
	return reachWithin(rootApplies(item), project);
}

/**
 * How an item that reaches a place is named there, as an entry is
 * (`reachLabel`): "Only storefront", "All of acme", "Parts of acme",
 * "Everywhere".
 *
 * @param project - The page's project; null on a workspace's page.
 */
export function foundReachLabel(
	item: Reaching,
	reach: Reach,
	ws: string,
	project: string | null
): string {
	const applies = rootApplies(item);
	const own = item.project ?? (applies.when === 'paths' ? projectOf(applies.globs) : null);
	return reachLabel(reach, applies, ws, own ?? project);
}

/**
 * How an item stands, in one word for a badge and a filter:
 *
 * - `split`: the machines have more than one content of it.
 * - `unread`: its one copy was not read on its machine.
 * - `absent`, `differs`, `waiting`, `same`: how its one copy stands to the
 *   hub's entries.
 */
export type FoundState = 'absent' | 'differs' | 'split' | 'waiting' | 'same' | 'unread';

/** The order a list shows them in: what asks for a decision first. */
export const FOUND_STATES: FoundState[] = [
	'absent',
	'differs',
	'split',
	'waiting',
	'same',
	'unread'
];

export const FOUND_STATE_LABEL: Record<FoundState, string> = {
	absent: 'not in the hub',
	differs: 'differs from the hub',
	split: 'differs between machines',
	waiting: 'waits as a draft',
	same: 'in the hub',
	unread: 'not read'
};

/** How one copy stands, as a `FoundState` (never `split`). */
export const copyState = (copy: Pick<HarnessFoundCopy, 'problem' | 'standing'>): FoundState =>
	copy.problem !== null ? 'unread' : copy.standing.is;

export const foundState = (item: Pick<HarnessFound, 'copies'>): FoundState =>
	item.copies.length > 1 ? 'split' : item.copies[0] ? copyState(item.copies[0]) : 'unread';

/** Whether an import makes something of a copy: it was read, and the hub
 * neither holds exactly it nor has it waiting. */
export const importable = (copy: Pick<HarnessFoundCopy, 'problem' | 'standing'>): boolean =>
	copy.problem === null && (copy.standing.is === 'absent' || copy.standing.is === 'differs');

/** What a copy holds, in a few words. */
export function sizeText(copy: Pick<HarnessFoundCopy, 'files' | 'lines' | 'problem'>): string {
	if (copy.problem !== null) return 'not read';
	const lines = copy.lines === null ? '' : `${copy.lines} ${copy.lines === 1 ? 'line' : 'lines'}`;
	return copy.files > 1 ? `${lines}${lines ? ' · ' : ''}${copy.files} files` : lines || '1 file';
}

/**
 * A text as a name the hub takes: lower-case letters and digits, with a
 * `-` for whatever else stood between them; `fallback` when nothing is
 * left.
 *
 * @example
 * slug('My Project') // 'my-project'
 * slug('…', 'instruction') // 'instruction'
 */
export function slug(text: string, fallback = 'instruction'): string {
	const made = text
		.normalize('NFKD')
		.replace(/[\u0300-\u036f]/g, '')
		.toLowerCase()
		.replace(/[^a-z0-9._-]+/g, '-')
		.replace(/^[^a-z0-9]+/, '')
		.slice(0, 64)
		.replace(/[.-]+$/, '');
	return validName(made) ? made : fallback;
}

/** An entry as far as its name being taken goes. */
type Named = Pick<HarnessEntry, 'kind' | 'scope' | 'name' | 'removed_at'>;

/** A file on disk as far as holding a name goes. */
type Lying = Pick<HarnessFound, 'kind' | 'workspace' | 'project' | 'path' | 'name'>;

/**
 * Whether an item lies where an entry of its name is written: a rule
 * directly under `rules` or a skill, in a Claude directory or at a
 * workspace's root. The hub takes such a file as that entry's, imported
 * or not; anything else (a `CLAUDE.md`, a project's files, a rule in a
 * directory under `rules`) is an entry's only once it was imported.
 */
export const atEntry = (item: Pick<Lying, 'kind' | 'project' | 'path' | 'name'>): boolean =>
	item.project === null &&
	item.name !== null &&
	(item.kind === 'skill' ||
		(item.kind === 'rule' && !item.path.replace(/^(\.claude\/)?rules\//, '').includes('/')));

/**
 * The file that lies where an entry called `name` of an item's kind and
 * scope is written, when it is another file than the item: that file is
 * the entry of that name, so the hub refuses a new entry of it made of
 * anything else. Null where the name is free on disk.
 */
export function lyingAs<F extends Lying>(found: F[], item: Lying, name: string): F | null {
	const kind = entryKind(item.kind);
	const self = (other: Lying) =>
		other.project === item.project && other.kind === item.kind && other.path === item.path;
	return (
		found.find(
			(other) =>
				other.name === name &&
				other.workspace === item.workspace &&
				entryKind(other.kind) === kind &&
				atEntry(other) &&
				!self(other)
		) ?? null
	);
}

/**
 * The names a new entry made of an item cannot have: the ones the hub's
 * entries of its kind and scope have, and with `found` the ones of other
 * files that lie where such an entry is written (`lyingAs`). NOTE: not a
 * removed entry's: what is imported under its name is a draft that
 * brings it back.
 */
export function takenNames(
	entries: Named[],
	item: Pick<HarnessFound, 'kind' | 'workspace'> & Partial<Lying>,
	found: Lying[] = []
): Set<string> {
	const kind = entryKind(item.kind);
	const own = (entry: Named) =>
		entry.removed_at === null &&
		entry.kind === kind &&
		(entry.scope.at === 'everywhere'
			? item.workspace === null
			: entry.scope.workspace === item.workspace);
	const whole: Lying = { project: null, path: '', name: null, ...item };
	const lying = found.filter(
		(other) => other.name !== null && lyingAs([other], whole, other.name) !== null
	);
	return new Set([
		...entries.filter(own).map((entry) => entry.name),
		...lying.map((other) => other.name ?? '')
	]);
}

/** The name an item has by where it lies, whoever has that name. */
function ownName(
	item: Pick<HarnessFound, 'kind' | 'workspace' | 'project' | 'path' | 'name'>
): string {
	if (item.name !== null) return item.name;
	const last = item.path.split('/').pop() ?? item.path;
	if (item.kind === 'skill') return slug(last, 'skill');
	if (item.kind === 'rule') {
		// NOTE: a rule in a directory under `rules` is named with that directory, as the hub names it
		const under = item.path.split('/rules/').pop() ?? last;
		return slug(under.replace(/^rules\//, '').replace(/\.md$/i, ''));
	}
	const base = item.workspace === null ? 'global' : slug(item.project ?? item.workspace);
	const tail = /\.local\.md$/i.test(last)
		? '-local'
		: item.path.startsWith('.claude/')
			? '-claude-dir'
			: '';
	return slug(`${base.slice(0, 64 - tail.length)}${tail}`);
}

/**
 * The name an entry made of an item is proposed under: a rule's and a
 * skill's own; for a file, which has none, its place's (`global` for a
 * machine's Claude directory, else the project's or the workspace's
 * name), with `-local` for a `CLAUDE.local.md` and `-claude-dir` for the
 * `CLAUDE.md` inside `.claude`. Where an entry has that name (`taken`), a
 * project's item gets its project before it and anything else a number
 * after; a skill keeps its own, since it is called by it.
 *
 * @example
 * suggestName({ kind: 'file', workspace: null, project: null, path: 'CLAUDE.md', name: null }) // 'global'
 * suggestName({ kind: 'file', workspace: 'acme', project: 'storefront', path: 'CLAUDE.local.md', name: null }) // 'storefront-local'
 * suggestName({ kind: 'rule', workspace: 'acme', project: 'shop', path: '.claude/rules/style.md', name: 'style' }, new Set(['style'])) // 'shop-style'
 */
export function suggestName(
	item: Pick<HarnessFound, 'kind' | 'workspace' | 'project' | 'path' | 'name'>,
	taken: ReadonlySet<string> = new Set()
): string {
	const own = ownName(item);
	if (!taken.has(own) || item.kind === 'skill') return own;
	const tries = [
		...(item.project === null ? [] : [`${slug(item.project)}-${own}`]),
		...[2, 3, 4, 5, 6, 7, 8, 9].map((n) => `${own.slice(0, 62)}-${n}`)
	];
	return tries.find((name) => validName(name) && !taken.has(name)) ?? own;
}

/** A directory's name that is a glob's first part as it is written. */
const PLAIN_DIR = /^[A-Za-z0-9._-]+$/;

/**
 * Whether an import can put `paths` before a copy's text: a project's own
 * file or rule that was read and has no frontmatter. The hub takes a text
 * with a frontmatter as it is, and a skill is called by name wherever it
 * lies.
 */
export const pathable = (
	item: Pick<HarnessFound, 'kind' | 'project'>,
	copy: Pick<HarnessFoundCopy, 'frontmatter' | 'problem'>
): boolean =>
	item.project !== null && item.kind !== 'skill' && copy.problem === null && !copy.frontmatter;

/**
 * The globs an import proposes to put before a text as its `paths`: for a
 * project's own file or rule (`pathable`), the project's directory, since
 * in the hub an entry is its workspace's and `paths` say which project it
 * is for. Null where there is nothing to propose: nothing to put them
 * before, or a directory whose name is no plain first part of a glob.
 */
export function suggestPaths(
	item: Pick<HarnessFound, 'kind' | 'project'>,
	copy: Pick<HarnessFoundCopy, 'frontmatter' | 'problem'>
): string[] | null {
	if (item.project === null || !pathable(item, copy) || !PLAIN_DIR.test(item.project)) return null;
	return [`${item.project}/**`];
}

/**
 * What to know of a project's item that is imported with the text it has
 * and no `paths` from the form: the hub reads `paths` from the workspace's
 * root, a project's own file means them from the project's. Null for what
 * takes paths (`pathable`), and for what is no project's.
 */
export function pathsNote(
	item: Pick<HarnessFound, 'kind' | 'project'>,
	copy: Pick<HarnessFoundCopy, 'applies' | 'frontmatter' | 'problem'>
): string | null {
	if (item.project === null || pathable(item, copy)) return null;
	if (copy.applies.when === 'paths')
		return `Its paths are meant from ${item.project}/; the hub reads an entry's paths from the workspace's root. After the import, put ${item.project}/ before each of them.`;
	return item.kind === 'skill'
		? `A skill is taken as it is: in the hub it is the whole workspace's, not ${item.project}'s alone.`
		: `It has a frontmatter of its own, so the import adds no paths: in the hub it is the whole workspace's until its paths say ${item.project}/**.`;
}

/** One copy picked for an import, with what the form holds for it. */
export type Picked = {
	item: HarnessFound;
	copy: HarnessFoundCopy;
	/** The entry's name: the form's, or the name of the entry it belongs to. */
	name: string;
	/** Globs, a comma between; empty for none. Sent only for what takes
	 * them (`pathable`), which is where the form shows them. */
	paths: string;
};

/** The entry a copy belongs to, among the ones the panel has; null for a
 * copy that becomes an entry of its own, and where the entries are not
 * known. */
export const entryOf = <E extends Pick<HarnessEntry, 'id'>>(
	copy: Pick<HarnessFoundCopy, 'standing'>,
	entries: E[] | null
): E | null => {
	const s = copy.standing;
	return s.is === 'absent' ? null : (entries?.find((entry) => entry.id === s.entry) ?? null);
};

/**
 * A copy as the import form first shows it. With the hub's `entries`: a
 * name no entry has, and for a copy that becomes a draft of an entry the
 * paths that entry has now (its published version's, else its newest
 * draft's), so that an import changes the text and not where it applies;
 * an entry with neither gets the proposal. With what lies on disk
 * (`found`): no name that is another file's by where it lies.
 */
export function pickOf(
	item: HarnessFound,
	copy: HarnessFoundCopy,
	entries: HarnessEntry[] | null = null,
	found: HarnessFound[] | null = null
): Picked {
	const s = copy.standing;
	const entry = entryOf(copy, entries);
	const applies = (entry && leading(entry)?.applies) ?? null;
	const globs = !pathable(item, copy)
		? []
		: applies
			? applies.when === 'paths'
				? applies.globs
				: []
			: (suggestPaths(item, copy) ?? []);
	return {
		item,
		copy,
		name:
			s.is === 'absent' ? suggestName(item, takenNames(entries ?? [], item, found ?? [])) : s.name,
		paths: globs.join(', ')
	};
}

/**
 * What is wrong with a pick as the form holds it, in a sentence; nothing
 * when the hub can be asked. `others` are the picks before it: two of one
 * import cannot make the same entry. With the hub's `entries` and what
 * lies on disk (`found`), a new entry's name that an entry has, or that
 * is another file's by where it lies, is said before the hub refuses it.
 */
export function pickProblem(
	pick: Picked,
	others: Picked[] = [],
	entries: Named[] | null = null,
	found: HarnessFound[] | null = null
): string | undefined {
	if (!validName(pick.name))
		return 'A name is lower-case letters, digits, “.”, “_” and “-”, a letter or a digit first, at most 64.';
	const kind = entryKind(pick.item.kind);
	const same = (other: Picked) =>
		other.name === pick.name &&
		other.item.workspace === pick.item.workspace &&
		entryKind(other.item.kind) === kind;
	if (others.some(same)) return `Another one of this import becomes “${pick.name}” already.`;
	if (pick.copy.standing.is === 'absent' && takenNames(entries ?? [], pick.item).has(pick.name)) {
		const what = `${kind === 'instruction' ? 'an' : 'a'} ${KIND_LABEL[kind].toLowerCase()}`;
		const where = pick.item.workspace ?? 'everywhere';
		const skill = kind === 'skill' ? ' A skill is called by its name: its name: line follows.' : '';
		return `The hub has ${what} “${pick.name}” for ${where} already, and this file is not that one: give it another name.${skill}`;
	}
	const lying =
		pick.copy.standing.is === 'absent' ? lyingAs(found ?? [], pick.item, pick.name) : null;
	if (lying)
		return `${foundPath(lying)} lies where “${pick.name}” is written, so that file is “${pick.name}”: give this one another name.`;
	return undefined;
}

/**
 * A pick as the hub is asked for it: the name only for a new entry, the
 * globs only for what takes them and where the form has some, and the
 * version a copy that differs was compared with, which a publish in the
 * same step replaces.
 */
export function importItem(pick: Picked, globs: string[]): HarnessImportItem {
	const s = pick.copy.standing;
	return {
		found: pick.copy.id,
		...(s.is === 'absent' ? { name: pick.name } : {}),
		...(globs.length && pathable(pick.item, pick.copy) ? { paths: globs } : {}),
		...(s.is === 'differs' ? { over: s.version } : {})
	};
}

/**
 * Whether publishing a pick in the same step replaces a version that is
 * published now. With the hub's `entries` by the entry itself; without,
 * by the copy differing from an entry at all.
 */
export function replaces(
	copy: Pick<HarnessFoundCopy, 'standing'>,
	entries: Pick<HarnessEntry, 'id' | 'published' | 'removed_at'>[] | null
): boolean {
	if (copy.standing.is !== 'differs') return false;
	const entry = entryOf(copy, entries);
	return entry ? entry.published !== null && entry.removed_at === null : entries === null;
}

/** What came of one item of an import, in words, and whether it is good news. */
export function resultText(
	result: HarnessImportResult,
	name: string
): { ok: boolean; text: string } {
	const made = result.version !== undefined ? `version ${result.version} of “${name}”` : null;
	if (made && result.published) return { ok: true, text: `Published as ${made}.` };
	if (made && result.refused)
		return { ok: false, text: `Kept as a draft, ${made}; not published: ${result.refused.why}.` };
	if (made) return { ok: true, text: `A draft now, ${made}.` };
	return {
		ok: false,
		text: result.refused ? `Not imported: ${result.refused.why}.` : 'Not imported.'
	};
}

/** The address of one copy's page. */
export const foundHref = (copy: Pick<HarnessFoundCopy, 'id'>): string =>
	`/harness/found/${copy.id}`;
