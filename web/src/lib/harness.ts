// Instructions and skills the hub keeps (the Harness area): what its
// pages say of an entry, of a version and of whoever made or decided it,
// and what a publish has to say. Plain functions; the tests are beside.

import type {
	HarnessApplies,
	HarnessBehind,
	HarnessEntry,
	HarnessEvent,
	HarnessFile,
	HarnessKind,
	HarnessOrigin,
	HarnessPublish,
	HarnessScope,
	HarnessState,
	HarnessVersion
} from './api/types';

export const KIND_LABEL: Record<HarnessKind, string> = {
	instruction: 'Instruction',
	skill: 'Skill'
};

/** What a kind is, in a line. */
export const KIND_HINT: Record<HarnessKind, string> = {
	instruction:
		'Text Claude always has, or has when it touches matching files (paths: in its frontmatter). One markdown file.',
	skill: 'A skill as Claude Code defines it: SKILL.md and whatever stands beside it; /name runs it.'
};

export const STATE_LABEL: Record<HarnessState, string> = {
	draft: 'draft',
	published: 'published',
	replaced: 'replaced',
	rejected: 'rejected',
	withdrawn: 'withdrawn'
};

/** Where an entry applies, in a word. */
export const scopeLabel = (scope: HarnessScope): string =>
	scope.at === 'everywhere' ? 'Everywhere' : scope.workspace;

/** What stands for everywhere among the workspaces' names. */
export const EVERYWHERE = '*';

/** The same as one string, for a filter's value and a sort: a workspace's
 * name, or `EVERYWHERE`. */
export const scopeKey = (scope: HarnessScope): string =>
	scope.at === 'everywhere' ? EVERYWHERE : scope.workspace;

/** The file a kind's own text is in. */
export const mainFile = (kind: HarnessKind, name: string): string =>
	kind === 'instruction' ? `${name}.md` : 'SKILL.md';

/**
 * Where Claude Code looks for an entry on a machine: under the machine's
 * Claude directory for everywhere, under the workspace's root for a
 * workspace.
 *
 * @example
 * placeOf({ kind: 'skill', scope: { at: 'everywhere' }, name: 'release' }) // '~/.claude/skills/release/'
 */
export function placeOf(entry: Pick<HarnessEntry, 'kind' | 'scope' | 'name'>): string {
	const base = entry.scope.at === 'everywhere' ? '~/.claude' : `${entry.scope.workspace}/.claude`;
	return entry.kind === 'instruction'
		? `${base}/rules/${entry.name}.md`
		: `${base}/skills/${entry.name}/`;
}

/** How an entry stands: removed, with a published version, or never published. */
export type Standing = 'removed' | 'published' | 'unpublished';

export const standing = (entry: HarnessEntry): Standing =>
	entry.removed_at !== null ? 'removed' : entry.published ? 'published' : 'unpublished';

export const STANDING_LABEL: Record<Standing, string> = {
	removed: 'removed',
	published: 'published',
	unpublished: 'never published'
};

/**
 * Who made or decided something, in a few words: a device by its label
 * (or its number where this token is not told labels), a session by the
 * start of its id, a machine by its name.
 */
export function whoOf(origin: HarnessOrigin | null | undefined): string {
	if (!origin) return 'nobody';
	switch (origin.kind) {
		case 'panel':
			return origin.detail ?? (origin.token !== null ? `device ${origin.token}` : 'the panel');
		case 'session':
			return origin.detail ? `session ${origin.detail.slice(0, 8)}` : 'a session';
		case 'machine':
			return origin.detail ? `changed on ${origin.detail}` : 'changed on a machine';
		case 'builtin':
			return 'ccdash';
		case 'import':
			return origin.detail ? `imported from ${origin.detail}` : 'imported';
	}
}

/** The session a draft came from, for a link; null for any other origin. */
export const sessionOf = (origin: HarnessOrigin): string | null =>
	origin.kind === 'session' ? origin.detail : null;

/** Whether a draft was made from another version than the one published now. */
export const isStale = (draft: HarnessVersion, entry: HarnessEntry): boolean =>
	draft.state === 'draft' && draft.base !== (entry.published?.version ?? null);

/**
 * Why a draft that is behind was not merged with the published version.
 *
 * @param why - What the hub says of it (`HarnessView.behind`).
 * @returns A sentence; empty where there is nothing to add.
 */
export function behindText(why: HarnessBehind | undefined): string {
	if (why?.nothing_new)
		return 'Everything it changes is in the published version already: reject it.';
	if (why?.refused) return `ccdash could not merge the two: ${why.refused}.`;
	if (!why?.clashes.length) return '';
	return `Both change the same lines of ${why.clashes.join(', ')}, so ccdash could not merge them.`;
}

/** Whether the entry was removed after a draft was made: publishing it
 * brings the entry back, and the hub wants that said. */
export const fromBeforeRemoval = (draft: HarnessVersion, entry: HarnessEntry): boolean =>
	entry.removed_at !== null && draft.created_at <= entry.removed_at;

/** What publishing a draft asks of the hub, and what the owner is told
 * before: a sentence each. */
export type PublishPlan = {
	body: HarnessPublish;
	says: string[];
	/** What the button that sends `body` reads. */
	label: string;
	care: boolean;
};

export function publishPlan(draft: HarnessVersion, entry: HarnessEntry): PublishPlan {
	const current = entry.published?.version ?? null;
	const stale = isStale(draft, entry);
	const back = fromBeforeRemoval(draft, entry);
	const says: string[] = [];
	if (entry.removed_at !== null) {
		says.push(
			back
				? `“${entry.name}” was removed after this draft was made: publishing brings it back.`
				: `“${entry.name}” is removed: publishing brings it back.`
		);
	} else if (current === null) {
		says.push(`Version ${draft.version} becomes the first published version of “${entry.name}”.`);
	} else {
		says.push(`Version ${draft.version} replaces version ${current} of “${entry.name}”.`);
	}
	if (stale && current !== null) {
		says.push(
			draft.base === null
				? `It was made from nothing, and version ${current} is published: what version ${current} says is lost unless this draft has it too.`
				: `It was made from version ${draft.base}, and version ${current} was published since: what changed in between is lost unless this draft has it too.`
		);
	}
	return {
		body: { over: stale ? current : null, back },
		says,
		label:
			stale && current !== null
				? `Publish over version ${current}`
				: entry.removed_at !== null
					? 'Publish and bring it back'
					: 'Publish',
		care: stale || entry.removed_at !== null
	};
}

/**
 * The version a draft names as made from, when its text starts from the
 * text of `from`: a version that was published is that version itself; a
 * draft (or one rejected or withdrawn) hands on what it was made from, so
 * that a draft edited further stays behind where it was behind.
 */
export const baseOf = (from: HarnessVersion | null | undefined): number | null =>
	!from ? null : from.state === 'published' || from.state === 'replaced' ? from.version : from.base;

/** One line of an entry's log, in words. */
export function eventText(event: HarnessEvent): string {
	const v = event.version !== null ? `version ${event.version}` : 'a version';
	switch (event.what) {
		case 'made':
			return `made, with ${v} as its first draft`;
		case 'draft':
			return `${v} drafted`;
		case 'restored':
			return `${v} drafted from version ${event.from ?? '?'} as it was`;
		case 'published': {
			const parts = [`${v} published`];
			if (event.replaced !== null) parts.push(`replacing version ${event.replaced}`);
			if (event.over) parts.push('over a newer version than it was made from');
			if (event.back) parts.push('which brought the entry back');
			return parts.join(', ');
		}
		case 'rejected':
			return `${v} rejected`;
		case 'withdrawn':
			return `${v} withdrawn`;
		case 'removed':
			return 'removed';
	}
}

/** The files of one version and what the hub says of them, as a page read them. */
export type Loaded = { files: HarnessFile[]; warnings: string[] };

/** A file of text as the API takes it. */
export const textFile = (path: string, content: string, executable = false): HarnessFile => ({
	path,
	content,
	encoding: 'text',
	executable
});

/**
 * The text a new entry starts from: an instruction's heading, a skill's
 * frontmatter with its name and an empty description to fill in; either
 * with a `paths:` list when it is to apply to some files only.
 *
 * @param paths - Globs, a comma between; empty for a text Claude always has.
 */
export function starter(kind: HarnessKind, name: string, paths = ''): HarnessFile[] {
	const globs = globsOf(paths);
	const list = globs.length
		? `paths:\n${globs.map((glob) => `  - ${JSON.stringify(glob)}`).join('\n')}\n`
		: '';
	if (kind === 'skill') {
		return [textFile('SKILL.md', `---\nname: ${name}\ndescription: \n${list}---\n\n# ${name}\n\n`)];
	}
	return [textFile(`${name}.md`, `${list ? `---\n${list}---\n\n` : ''}# ${name}\n\n`)];
}

/**
 * The globs of a line of them, a comma between: a comma inside braces
 * (`*.{ts,tsx}`) is the glob's own.
 */
export function globsOf(line: string): string[] {
	const globs: string[] = [];
	let depth = 0;
	let glob = '';
	for (const c of line) {
		if (c === '{') depth++;
		else if (c === '}') depth = Math.max(0, depth - 1);
		if (c === ',' && depth === 0) {
			globs.push(glob);
			glob = '';
		} else glob += c;
	}
	globs.push(glob);
	return globs.map((one) => one.trim()).filter(Boolean);
}

/** How the lines of a text end: `crlf` when every one ends in CR LF,
 * `mixed` when only some do or a CR stands alone, `lf` otherwise. */
export function lineEnds(text: string): 'lf' | 'crlf' | 'mixed' {
	if (!text.includes('\r')) return 'lf';
	const rest = text.replaceAll('\r\n', '');
	return rest.includes('\r') || rest.includes('\n') ? 'mixed' : 'crlf';
}

/** What a refused write says: the hub's sentence, or the panel's own for
 * a body that was too large to reach it (413, with whatever a proxy sent). */
export function refusalText(error: unknown): string {
	if ((error as { status?: number } | null)?.status === 413)
		return 'These files are more than the hub takes in one request (2 MiB a version, less behind some proxies).';
	return error instanceof Error ? error.message : String(error);
}

/** Whether a name is one the hub's pattern takes: lower-case letters,
 * digits, `.`, `_` and `-`, a letter or a digit first, no dot last, at
 * most 64. The hub refuses more (names it keeps for itself, names Windows
 * keeps for devices) and says so when asked; this is for the form. */
export const validName = (name: string): boolean =>
	/^[a-z0-9][a-z0-9._-]{0,63}$/.test(name) && !name.endsWith('.');

/** Whether two lists of files are the same files: paths, content, the bit to run. */
export function sameFiles(a: HarnessFile[], b: HarnessFile[]): boolean {
	if (a.length !== b.length) return false;
	const byPath = new Map(a.map((file) => [file.path, file]));
	return b.every((file) => {
		const other = byPath.get(file.path);
		return (
			!!other &&
			other.content === file.content &&
			other.encoding === file.encoding &&
			other.executable === file.executable
		);
	});
}

/** The language a file's text is coloured as, by its name. */
export function langOf(path: string): string | null {
	const ext = /\.([a-z0-9]+)$/i.exec(path)?.[1]?.toLowerCase();
	const known: Record<string, string> = {
		md: 'markdown',
		sh: 'sh',
		bash: 'sh',
		py: 'python',
		js: 'javascript',
		mjs: 'javascript',
		ts: 'typescript',
		json: 'json',
		yml: 'yaml',
		yaml: 'yaml',
		toml: 'toml',
		nix: 'nix',
		rs: 'rust',
		html: 'xml',
		css: 'css'
	};
	return ext ? (known[ext] ?? null) : null;
}

/** The size in bytes of what a file holds. */
export function bytesOf(file: HarnessFile): number {
	if (file.encoding === 'base64') {
		const clean = file.content.replace(/[^A-Za-z0-9+/_-]/g, '');
		return Math.floor((clean.length * 3) / 4);
	}
	return new TextEncoder().encode(file.content).length;
}

/** The version that says what an entry is now: the published one, else
 * its newest draft. */
export const leading = (entry: HarnessEntry): HarnessVersion | null =>
	entry.published ??
	entry.drafts.reduce<HarnessVersion | null>(
		(newest, draft) => (newest && newest.version > draft.version ? newest : draft),
		null
	);

/** When Claude Code has an entry's text (`leading`'s word). */
export const appliesOf = (entry: HarnessEntry): HarnessApplies =>
	leading(entry)?.applies ?? { when: 'always' };

/** A glob without the `./` or `/` it may start with. */
const fromRoot = (glob: string): string => glob.replace(/^(\.\/)*\/?/, '');
const WILD = /[*?[\]{}!]/;
/** Whether a first part names a directory: no wildcard, and not a step
 * out of the root or in place. */
const named = (first: string): boolean =>
	first !== '' && first !== '.' && first !== '..' && !WILD.test(first);

/**
 * The one directory directly under the root that every glob lies in. For
 * a workspace's entry the root is the workspace's, so this is the project
 * the entry is for; null when the globs reach further (several
 * directories, a wildcard first, a file of the root itself).
 *
 * @example
 * projectOf(['storefront/**', 'storefront/tests/*.ts']) // 'storefront'
 * projectOf(['storefront/**', 'docs/**']) // null
 */
export function projectOf(globs: string[]): string | null {
	let found: string | null = null;
	for (const glob of globs) {
		const path = fromRoot(glob);
		const cut = path.indexOf('/');
		const first = cut === -1 ? '' : path.slice(0, cut);
		if (!named(first)) return null;
		if (found !== null && found !== first) return null;
		found = first;
	}
	return found;
}

/** Whether a glob can match a file under the directory `project`. NOTE: a
 * wildcard in the first part is taken as "may": the panel does not match
 * globs, it tells which entries are worth a look on a project's page. */
function reaches(glob: string, project: string): boolean {
	const path = fromRoot(glob);
	if (path.startsWith('**')) return true;
	const cut = path.indexOf('/');
	if (cut === -1) return false;
	const first = path.slice(0, cut);
	return named(first) ? first === project : first !== '.' && first !== '..';
}

/** How an entry reaches a place; see `reachOf`. */
export type Reach = 'project' | 'workspace' | 'everywhere';

/**
 * How an entry reaches a place, which is a workspace or one project of
 * it (a directory under the workspace's root); null when it does not.
 *
 * - `project`: for that project alone, every glob of its `paths` lies in
 *   the project's directory. On a workspace's page: for one of its
 *   projects (`projectOf` says which).
 * - `workspace`: the workspace's own and here like anywhere in it: no
 *   `paths`, globs that reach this project among others, or a `paths` the
 *   hub does not read for sure.
 * - `everywhere`: an entry for every machine and workspace. NOTE: its
 *   globs are matched from wherever a session starts, so nothing is
 *   concluded from them.
 */
export function reachOf(entry: HarnessEntry, ws: string, project: string | null): Reach | null {
	if (entry.scope.at === 'everywhere') return 'everywhere';
	if (entry.scope.workspace !== ws) return null;
	return reachWithin(appliesOf(entry), project);
}

/**
 * How a text of a workspace that Claude has by `applies` reaches that
 * workspace (`project` null) or one project of it; null when its globs
 * lie in another project alone. `reachOf` says what the words mean.
 */
export function reachWithin(applies: HarnessApplies, project: string | null): Reach | null {
	if (applies.when !== 'paths') return 'workspace';
	const own = projectOf(applies.globs);
	if (project === null) return own === null ? 'workspace' : 'project';
	if (own !== null) return own === project ? 'project' : null;
	return applies.globs.some((glob) => reaches(glob, project)) ? 'workspace' : null;
}

/** The project a workspace's entry is for, by its `paths`; null for an
 * entry of the whole workspace or of everywhere. */
export const projectFor = (entry: HarnessEntry): string | null => {
	const applies = appliesOf(entry);
	return entry.scope.at === 'workspace' && applies.when === 'paths'
		? projectOf(applies.globs)
		: null;
};

/** When Claude has a text, in a word or two: after "Claude has it". */
export function whenText(applies: HarnessApplies): string {
	if (applies.when === 'always') return 'always';
	if (applies.when === 'unread') return 'when, is not known';
	return `touching ${applies.globs.join(', ')}`;
}

/** Why the hub does not say when Claude has a text. NOTE: not "its
 * paths": most such texts have none, only a frontmatter that is not read. */
export const UNREAD_WHY =
	'The hub does not read all of this frontmatter, so it cannot say whether a paths: holds the text to some files.';

/**
 * How an entry that reaches a place is named there: the project it is
 * for alone, the whole workspace, parts of it (globs that reach further
 * than one project), or everywhere.
 *
 * @param project - The page's project, else the one the entry is for.
 */
export function reachLabel(
	reach: Reach,
	applies: HarnessApplies,
	ws: string,
	project: string | null
): string {
	if (reach === 'everywhere') return 'Everywhere';
	if (reach === 'project') return `Only ${project}`;
	return applies.when === 'paths' ? `Parts of ${ws}` : `All of ${ws}`;
}

/** The address of the form for a new entry, with what is known already. */
export function newHref(known: {
	kind?: HarnessKind;
	ws?: string;
	project?: string | null;
}): string {
	const query = new URLSearchParams();
	if (known.kind) query.set('kind', known.kind);
	if (known.ws) query.set('at', known.ws);
	if (known.project) query.set('project', known.project);
	const text = query.toString();
	return text ? `/harness/new?${text}` : '/harness/new';
}
