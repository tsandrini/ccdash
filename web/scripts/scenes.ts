// What `just rig shot` is told to do before a picture: the steps (a
// click, a field filled, a key pressed, a check), the rows a scene wants
// on the rig, and the scene files (`web/scenes/*.scenes`). Parsing and
// naming only: nothing here opens a browser or a file, so the tests read
// it too (`tests/scenes.test.ts`). The sweep that runs them is
// `viewports.mjs`; docs/development.md §5 has the words in a table.

/** Width × height in CSS pixels, the device pixel ratio, touch. */
export const VIEWPORTS: Record<string, readonly [number, number, number, boolean]> = {
	'phone-small': [360, 740, 3, true],
	phone: [412, 915, 2.6, true],
	'phone-landscape': [740, 360, 3, true],
	tablet: [800, 1280, 2, true],
	upright: [864, 1536, 1.25, false],
	'laptop-small': [1280, 800, 1, false],
	laptop: [1920, 1080, 1, false],
	'desktop-4k': [2560, 1440, 1.5, false]
};

/**
 * One thing done on the page, in the order given. `target` is a selector
 * as Playwright reads it (`data-testid=key-new`, `role=button[name="New
 * key"]`, `text=Done`, CSS), `line` the step as it was written.
 */
export type Step =
	/** Clicks it (`menu`: with the right button), moves the pointer over it; `wait` is for what takes long to come. */
	| { kind: 'click' | 'menu' | 'hover' | 'wait'; target: string; line: string }
	/** Types `text` into a field, in the place of what it held. */
	| { kind: 'fill'; target: string; text: string; line: string }
	/** The check: it is there, with `text` in it when one is given. */
	| { kind: 'see'; target: string; text?: string; line: string }
	/** The other check: it is not there (any more). */
	| { kind: 'gone'; target: string; line: string }
	/** Presses a key where the focus is: `Escape`, `Enter`, `Control+K`. */
	| { kind: 'press'; key: string; line: string }
	/** Moves a finger across it, `to` the left or the right. */
	| { kind: 'swipe'; target: string; to: 'left' | 'right'; line: string }
	/** Moves two fingers over it, `to` further apart (out) or closer together (in). */
	| { kind: 'pinch'; target: string; to: 'out' | 'in'; line: string }
	/** Goes one step back in the browser's history, as its Back button does. */
	| { kind: 'back'; line: string }
	/** Waits out what the page sends a moment after a change (a draft):
	 * the next picture's checks then have what the hub said to it. */
	| { kind: 'pause'; line: string }
	/** A picture here, with the checks every picture gets. */
	| { kind: 'shot'; name: string; line: string };

/**
 * What a token is given, as `POST /tokens` takes it: what it may do, and
 * the workspaces it is held to (left out: it sees all of them).
 */
export type GrantBody = ({ preset: string } | { codes: string[] }) & { workspaces?: string[] };

/** A token a scene wants in the list before its page opens. */
export type Row = {
	/** A key, or a pairing link nobody opened yet. */
	kind: 'key' | 'link';
	label: string;
	grant: GrantBody;
	/** A key's life in days from now; neither this nor `ended`: until it is revoked. */
	days?: number;
	/** A key whose end was this many days ago. */
	ended?: number;
	line: string;
};

/** A route, what is done there, and the rows it is done to. */
export type Scene = {
	name: string;
	route: string;
	/** The key the panel is signed in with: a preset or codes, held to
	 * workspaces with `@` ({@link grantOf}); none: the rig's own token. */
	as?: string;
	rows: Row[];
	steps: Step[];
};

/** A scene file: the scenes of one area of the panel. */
export type SceneFile = {
	/** The file's first comment line: what the area is. */
	about: string;
	/** The viewports its scenes are taken at unless `--only` says otherwise; none: all. */
	viewports?: string[];
	scenes: Scene[];
};

/**
 * What was asked for cannot be done as it was written: a line that is no
 * step, a scene that is not there. The sweep says it and starts nothing.
 */
export class Refused extends Error {}

const STEPS = [
	'click',
	'menu',
	'fill',
	'press',
	'hover',
	'swipe',
	'pinch',
	'back',
	'wait',
	'pause',
	'see',
	'gone',
	'shot'
];
const ROWS = ['key', 'link'];
/** What may be part of a file's name: a scene's name, a picture's. */
const NAME = /^[a-z0-9][a-z0-9-]*$/;
/** A text at the end of a line: in double quotes, as JSON writes one. */
const TEXT_LAST = /^(.*\S)\s+("(?:[^"\\]|\\.)*")$/;
const TEXT_FIRST = /^("(?:[^"\\]|\\.)*")(?:\s+(.*))?$/;
/** The hub's longest life of a key (`tokens::MAX_KEY_DAYS`). */
const MAX_KEY_DAYS = 3650;
/** The hub keeps an ended key a week (`tokens::KEEP_DEAD_MS`): past that the row is gone. */
const MAX_ENDED_DAYS = 6;

function quoted(json: string): string {
	try {
		return JSON.parse(json) as string;
	} catch {
		throw new Refused(`${json} is no text: double quotes around it, a quote inside as \\"`);
	}
}

/**
 * What a token is given, from one word.
 *
 * @param word - A preset's name, or permissions with commas between;
 *   after an `@`, the workspaces the token is held to, with commas
 *   between.
 * @returns The body's part for `POST /tokens`: a code has a colon, a
 *   preset has none; without an `@` the token sees every workspace.
 * @throws Refused for an `@` with nothing before or after it, and for two.
 *
 * @example
 * grantOf('read-only') // { preset: 'read-only' }
 * grantOf('devices:read,sessions:read') // { codes: ['devices:read', 'sessions:read'] }
 * grantOf('observer@acme,personal') // { preset: 'observer', workspaces: ['acme', 'personal'] }
 */
export function grantOf(word: string): GrantBody {
	const [grant, held, ...more] = word.split('@');
	const names = held?.split(',') ?? [];
	if (!grant || more.length || (held !== undefined && names.some((name) => !name)))
		throw new Refused(
			`'${word}' is no grant: a preset or permissions, and after an @ the workspaces it is held to (owner@acme)`
		);
	const body = grant.includes(':') ? { codes: grant.split(',') } : { preset: grant };
	return held === undefined ? body : { ...body, workspaces: names };
}

/** Whether the grant `word` holds its token to some workspaces (`owner@acme`). */
export const isHeld = (word: string): boolean => word.includes('@');

/** The grant `word` without the workspaces it is held to: `owner@acme` is `owner`. */
export const grantWord = (word: string): string => word.split('@')[0];

/** `3d` as a number of days from 1 to `most`. */
function days(word: string | undefined, most: number, what: string): number {
	const n = /^(\d+)d$/.exec(word ?? '')?.[1];
	if (!n || Number(n) < 1 || Number(n) > most)
		throw new Refused(`${what} is a number of days from 1 to ${most} (3d), not '${word ?? ''}'`);
	return Number(n);
}

function row(kind: Row['kind'], rest: string, line: string): Row {
	const shape =
		kind === 'key'
			? 'key LABEL PRESET|CODES[@WORKSPACES] [<N>d | ended <N>d]'
			: 'link LABEL PRESET|CODES[@WORKSPACES]';
	const named = TEXT_FIRST.exec(rest);
	const [label, ...words] = named
		? [quoted(named[1]), ...(named[2] ?? '').split(/\s+/).filter(Boolean)]
		: rest.split(/\s+/).filter(Boolean);
	const [grant, ...life] = words;
	if (!label || !grant) throw new Refused(`a row is \`${shape}\``);
	const made: Row = { kind, label, grant: grantOf(grant), line };
	if (!life.length) return made;
	if (kind === 'link') throw new Refused(`a link lives an hour and takes no life: \`${shape}\``);
	if (life[0] === 'ended' && life.length <= 2)
		made.ended = days(
			life[1],
			MAX_ENDED_DAYS,
			'how long ago a key ended (the hub keeps it a week)'
		);
	else if (life.length === 1) made.days = days(life[0], MAX_KEY_DAYS, "a key's life");
	else throw new Refused(`a row is \`${shape}\``);
	return made;
}

function step(kind: string, rest: string, line: string): Step {
	switch (kind) {
		case 'press':
			if (!rest || /\s/.test(rest)) throw new Refused('press takes one key: Escape, Control+K');
			return { kind, key: rest, line };
		case 'pause':
			if (rest) throw new Refused('pause takes nothing: it waits as long as a draft is held back');
			return { kind, line };
		case 'back':
			if (rest) throw new Refused("back takes nothing: it is the browser's Back button");
			return { kind, line };
		case 'swipe': {
			const parts = /^(.*\S)\s+(left|right)$/.exec(rest);
			if (!parts)
				throw new Refused('swipe takes a selector and where the finger goes: left, right');
			return { kind, target: parts[1], to: parts[2] as 'left' | 'right', line };
		}
		case 'pinch': {
			const parts = /^(.*\S)\s+(out|in)$/.exec(rest);
			if (!parts) throw new Refused('pinch takes a selector and where the two fingers go: out, in');
			return { kind, target: parts[1], to: parts[2] as 'out' | 'in', line };
		}
		case 'shot':
			if (!NAME.test(rest))
				throw new Refused(
					`shot takes a name for the picture's file (small letters, digits, dashes), not '${rest}'`
				);
			return { kind, name: rest, line };
		case 'fill': {
			const parts = TEXT_LAST.exec(rest);
			if (!parts) throw new Refused('fill takes a selector and the text in double quotes');
			return { kind, target: parts[1], text: quoted(parts[2]), line };
		}
		case 'see': {
			const parts = TEXT_LAST.exec(rest);
			if (parts) return { kind, target: parts[1], text: quoted(parts[2]), line };
			if (!rest) throw new Refused('see takes a selector, and a text in double quotes after it');
			return { kind, target: rest, line };
		}
		case 'click':
		case 'menu':
		case 'hover':
		case 'wait':
		case 'gone':
			if (!rest) throw new Refused(`${kind} takes a selector`);
			return { kind, target: rest, line };
		default:
			throw new Refused(
				`'${kind}' is no step (${STEPS.join(', ')}) and no row (${ROWS.join(', ')})`
			);
	}
}

/**
 * Reads one line: a step, or a row for the rig.
 *
 * A step is its word and a selector as Playwright reads it. `fill` ends
 * in the text to type and `see` may end in a text to find, in double
 * quotes as JSON writes them, after a space; so a selector that itself
 * ends in such a text is written the other way (`text="Done"`, not
 * `>> "Done"`). `press` takes a key, `shot` the picture's name, `swipe`
 * ends in `left` or `right`, `pinch` in `out` or `in`, `pause` and
 * `back` take nothing.
 *
 * A row is `key LABEL PRESET|CODES[@WORKSPACES] [<N>d | ended <N>d]` or
 * `link LABEL PRESET|CODES[@WORKSPACES]`, the label one word or in double
 * quotes; after the `@`, the workspaces the token is held to.
 *
 * @param line - The line, without what is around it.
 * @returns The step or the row.
 * @throws Refused saying what the line should have been.
 *
 * @example
 * parseLine('click data-testid=key-new')
 * parseLine('menu data-testid=side-row >> nth=0')
 * parseLine('fill data-testid=token-label "CI script"')
 * parseLine('see data-testid=grant-count "9 of 28 picked"')
 * parseLine('key "Old script" read-only ended 2d')
 * parseLine('key "Tablet" observer@acme 30d')
 */
export function parseLine(line: string): Step | Row {
	const text = line.trim();
	const kind = text.split(/\s/, 1)[0];
	const rest = text.slice(kind.length).trim();
	return kind === 'key' || kind === 'link' ? row(kind, rest, text) : step(kind, rest, text);
}

/** Whether what a line said is a row for the rig rather than a step. */
export const isRow = (said: Step | Row): said is Row => said.kind === 'key' || said.kind === 'link';

/** Puts a line's row or step where it belongs; rows come before the page opens. */
function take(into: { rows: Row[]; steps: Step[] }, line: string) {
	const said = parseLine(line);
	if (!isRow(said)) into.steps.push(said);
	else if (into.steps.length)
		throw new Refused('a row is made before the page opens: it goes before the first step');
	else into.rows.push(said);
}

/**
 * Reads the steps given on the command line (`--do`, one each).
 *
 * @param lines - The lines, in their order.
 * @returns The rows to make first and the steps.
 * @throws Refused naming the line that is wrong.
 */
export function parseDo(lines: readonly string[]): { rows: Row[]; steps: Step[] } {
	const out = { rows: [] as Row[], steps: [] as Step[] };
	for (const line of lines) {
		try {
			take(out, line);
		} catch (e) {
			throw new Refused(`--do '${line}': ${(e as Error).message}`, { cause: e });
		}
	}
	return out;
}

/**
 * Reads a scene file.
 *
 * A line a statement, `#` for a comment, indentation as one likes. The
 * first comment line says what the file is about. Before the first
 * scene, `as PRESET|CODES[@WORKSPACES]` and `viewports NAME,…` hold for
 * all of them.
 * `scene NAME ROUTE` starts a scene; in it `as` (its own key), then its
 * rows, then its steps ({@link parseLine}).
 *
 * @param text - The file's content.
 * @param file - Its name, for the errors.
 * @returns The scenes in their order.
 * @throws Refused as `file:line: what is wrong`.
 *
 * @example
 * parseScenes('# Devices\nas owner\nscene new-key /settings/devices\n\tclick data-testid=key-new', 'devices.scenes')
 */
export function parseScenes(text: string, file: string): SceneFile {
	const out: SceneFile = { about: '', scenes: [] };
	/** The key every scene after it is signed in with, unless it names its own. */
	let whom: string | undefined;
	let scene: Scene | undefined;
	for (const [at, raw] of text.split('\n').entries()) {
		const line = raw.trim();
		try {
			if (at === 0 && line.startsWith('#')) out.about = line.replace(/^#\s*/, '');
			if (!line || line.startsWith('#')) continue;
			const [word, ...words] = line.split(/\s+/);
			if (word === 'scene') {
				const [name, route] = words;
				if (words.length !== 2 || !NAME.test(name) || !route.startsWith('/'))
					throw new Refused('a scene is `scene NAME ROUTE`: new-key /settings/devices');
				if (out.scenes.some((s) => s.name === name))
					throw new Refused(`there are two scenes '${name}'`);
				scene = { name, route, ...(whom ? { as: whom } : {}), rows: [], steps: [] };
				out.scenes.push(scene);
			} else if (word === 'as') {
				if (words.length !== 1)
					throw new Refused(
						'as takes a preset (owner) or permissions with commas between, and after an @ the workspaces the key is held to (owner@acme)'
					);
				// NOTE: read here, so that a wrong one is refused with its line
				grantOf(words[0]);
				if (!scene) whom = words[0];
				else if (scene.rows.length || scene.steps.length)
					throw new Refused("a scene's `as` goes before its rows and steps");
				else scene.as = words[0];
			} else if (word === 'viewports') {
				const names = words.join('').split(',');
				const unknown = names.filter((name) => !VIEWPORTS[name]);
				if (scene) throw new Refused('`viewports` is for the whole file: before the first scene');
				if (!words.length || unknown.length)
					throw new Refused(
						`viewports takes ${Object.keys(VIEWPORTS).join(', ')} with commas between, not '${words.join(' ')}'`
					);
				out.viewports = names;
			} else if (!scene) {
				throw new Refused(
					`'${word}' before the first scene: only \`as\` and \`viewports\` go there`
				);
			} else {
				take(scene, line);
			}
		} catch (e) {
			throw new Refused(`${file}:${at + 1}: ${(e as Error).message}`, { cause: e });
		}
	}
	return out;
}

/** A scene with the file it is from: what the sweep runs. */
export type Picked = Scene & { file: string; viewports?: string[] };

/**
 * The scenes a name on the command line means.
 *
 * @param files - The scene files, by their name without `.scenes`.
 * @param wanted - `devices` for every scene of that file, `devices/new-key` for one.
 * @returns The scenes, each with its file's name and viewports.
 * @throws Refused when there is no such file or scene, naming what there is.
 */
export function pickScenes(files: ReadonlyMap<string, SceneFile>, wanted: string): Picked[] {
	const [name, only, ...more] = wanted.split('/');
	const file = files.get(name);
	if (!file || more.length)
		throw new Refused(`No scenes '${name}': there are ${[...files.keys()].join(', ') || 'none'}.`);
	const scenes = file.scenes.filter((scene) => only === undefined || scene.name === only);
	if (!scenes.length)
		throw new Refused(
			`No scene '${only}' in ${name}: it has ${file.scenes.map((s) => s.name).join(', ')}.`
		);
	return scenes.map((scene) => ({ ...scene, file: name, viewports: file.viewports }));
}

/** A route's name in its screenshot's file: `/sessions/past?q=x` is `sessions-past-q-x`. */
export const slug = (route: string): string =>
	route.replace(/[^a-z0-9]+/gi, '-').replace(/^-|-$/g, '') || 'now';

/**
 * A picture's file name.
 *
 * @param viewport - The viewport's name.
 * @param label - The page ({@link slug} of its route) or the scene (`devices-new-key`).
 * @param part - Which picture of a sequence: its number and name; null for a page's only one.
 * @param suffix - What `--as` adds (`-as-read-only`), or nothing.
 *
 * @example
 * shotFile('phone', 'settings-devices', null, '') // 'phone-settings-devices.png'
 * shotFile('phone', 'devices-new-key', { n: 2, name: 'ticked' }, '') // 'phone-devices-new-key-2-ticked.png'
 */
export function shotFile(
	viewport: string,
	label: string,
	part: { n: number; name: string } | null,
	suffix: string
): string {
	return `${viewport}-${label}${part ? `-${part.n}-${part.name}` : ''}${suffix}.png`;
}

/**
 * A text as a pattern that finds it on a page: the same letters, with
 * whatever white space the page has between its words.
 *
 * @example
 * wordsOf('2 found').test('2\n found') // true
 * wordsOf('Read-only').test('read-only') // false
 */
export function wordsOf(text: string): RegExp {
	const escaped = text
		.trim()
		.split(/\s+/)
		.map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
	return new RegExp(escaped.join('\\s+'));
}

/**
 * A line the sweep prints, without what a page may show one time: a key's
 * secret, the token in a pairing link. A line quotes the page (what a
 * control says, what was found in the place of a text), and the pictures
 * of a made key stay on the rig while the output is pasted elsewhere.
 *
 * @example
 * unsecret('it is there, but says "ccd_Ab12_x9"') // 'it is there, but says "ccd_…"'
 * unsecret('http://127.0.0.1:7850/#token=Ab12') // 'http://127.0.0.1:7850/#token=…'
 */
export const unsecret = (line: string): string =>
	line.replace(/\bccd_[\w-]+/g, 'ccd_…').replace(/([#?&]token=)[^\s&"'`]+/g, '$1…');
