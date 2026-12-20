// Instructions and skills the hub keeps (the Harness area): what its
// pages say of an entry, of a version and of whoever made or decided it,
// and what a publish has to say. Plain functions; the tests are beside.

import type {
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
 * The text a new entry starts from: an instruction's heading (with a
 * `paths:` frontmatter when it is to apply to some files only), a skill's
 * frontmatter with its name and an empty description to fill in.
 */
export function starter(kind: HarnessKind, name: string, paths = ''): HarnessFile[] {
	if (kind === 'skill') {
		return [textFile('SKILL.md', `---\nname: ${name}\ndescription: \n---\n\n# ${name}\n\n`)];
	}
	const globs = globsOf(paths);
	const front = globs.length
		? `---\npaths:\n${globs.map((glob) => `  - ${JSON.stringify(glob)}`).join('\n')}\n---\n\n`
		: '';
	return [textFile(`${name}.md`, `${front}# ${name}\n\n`)];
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
