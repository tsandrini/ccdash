// Your review of a worktree: the files you looked at, each with the diff you
// saw, and the remarks you made. A file that changes afterwards comes back,
// with what is new in it. The remarks go to Claude with your next message
// in the session they were made in, unless they are held back. Kept by this
// browser. NOTE: it belongs to the hub, so a review begun at the desk goes
// on on the phone; until that is there, each browser has its own.

import { fetchWorktreeChanges } from './api/index';
import type { Changes } from './api/types';
import { layout } from './layout.svelte';
import { diffFiles } from './worktrees';
import { reviewMessage, standingOf, versionOf, type Now } from './review-message';
import { forget, keep, keptNames, recallKept } from './keep';
import { sinceThen, type Hunk, type Remark, type Since } from './review';
import type { Range } from './review-around';
import { Around } from './review-around.svelte';

type Looked = { text: string; at: number };
/** A remark being written: at most one in a file. */
export type Writing = Pick<Remark, 'path' | 'line' | 'side' | 'old' | 'code'> & { text: string };
type Kept = {
	looked: Record<string, Looked>;
	remarks: Remark[];
	writing?: Record<string, Writing>;
	session?: string | null;
	goes?: boolean | null;
	at: number;
};

const START = 'review ';
/** A review nobody touched for so long is of a worktree that is gone. */
const KEPT_MS = 30 * 24 * 3600_000;
const SAVE_MS = 250;
/** A message waits this long for the machine to say how the files are now. */
const READ_MS = 5000;

/** How the module was left: what is open, and the file at its top. */
export type ReviewView = {
	opened: Record<string, boolean>;
	only: Record<string, boolean>;
	near: Record<string, boolean>;
	filter: string;
	/** Directories folded in the tree. */
	folds: Record<string, boolean>;
	current: string | null;
	/** `off` is how far above the top the file begins, in pixels. */
	place: { file: string; off: number } | null;
};

/** What a file is to you: never seen, changed since you looked, or seen. */
export type Look = 'new' | 'changed' | 'seen';

export class Review {
	readonly name: string;
	readonly host: string;
	readonly path: string;
	/** The lines around the changes, as far as you asked for them. */
	readonly around: Around;
	/** The changes as last read, by whoever read them. */
	now = $state.raw<Now | null>(null);
	#session = $state<string | null>(null);
	/** You said whether they go along; null leaves it to the setting. */
	#goes = $state<boolean | null>(null);
	/** Where the module is to go, asked for from the chat. */
	jump = $state<{ path: string; line: number | null } | null>(null);
	writing = $state<Record<string, Writing>>({});
	looked = $state.raw<Record<string, Looked>>({});
	remarks = $state<Remark[]>([]);
	/** What was kept is here. */
	ready = $state(false);
	/** For the page's life, so a change of session loses no place. */
	view: ReviewView | null = null;
	#timer: ReturnType<typeof setTimeout> | undefined;

	constructor(name: string, host: string, path: string) {
		this.name = name;
		this.host = host;
		this.path = path;
		this.around = new Around(host, path);
		void recallKept<Kept>(START + name).then((kept) => {
			if (kept) {
				this.looked = { ...kept.looked, ...this.looked };
				this.remarks = [...kept.remarks, ...this.remarks];
				this.writing = { ...kept.writing, ...this.writing };
				this.#session ??= kept.session ?? null;
				this.#goes ??= kept.goes ?? null;
			}
			this.ready = true;
		});
	}

	/** Lines that show because a remark is on them. */
	said(path: string): Range[] {
		const writing = this.writing[path];
		return [...this.remarks, ...(writing ? [writing] : [])]
			.filter((r) => r.path === path && r.old !== undefined)
			.map((r) => [r.old! - 3, r.old! + r.code.split('\n').length + 2]);
	}
	/** What of a file shows: its changes, and what you asked for around them. */
	hunks(path: string, diff: string): { hunks: Hunk[]; rest: number | null } {
		return this.around.hunks(path, diff, this.said(path));
	}
	standing(path: string, diff: string): Look {
		const seen = this.looked[path];
		return !seen ? 'new' : seen.text === diff ? 'seen' : 'changed';
	}
	/** What is new in a file since you looked at it; null when you never did. */
	since(path: string, diff: string): Since | null {
		const seen = this.looked[path];
		return seen && seen.text !== diff ? sinceThen(seen.text, diff) : null;
	}
	look(path: string, diff: string, done: boolean) {
		const next = { ...this.looked };
		if (done) next[path] = { text: diff, at: Date.now() };
		else delete next[path];
		this.looked = next;
		this.#save();
	}

	/** Remarks still to be sent. */
	get open(): Remark[] {
		return this.remarks.filter((r) => r.sent === null);
	}
	/** The session whose messages take the remarks along. */
	get session(): string | null {
		return this.#session;
	}
	set session(session: string | null) {
		this.#session = session;
		this.#save();
	}
	/** They go with the next message of their session. */
	get goes(): boolean {
		return this.#goes ?? layout.now.remarks === 'itself';
	}
	set goes(goes: boolean) {
		this.#goes = goes;
		this.#save();
	}
	/** How many of them may be dealt with already. */
	get settled(): number {
		return this.open.filter((r) => standingOf(r, this.now).is === 'gone').length;
	}

	/** Begins a remark; what was begun there before goes on. */
	write(place: Omit<Writing, 'text'>) {
		const had = this.writing[place.path];
		const same = had && had.line === place.line && had.side === place.side;
		const text = had?.text ?? '';
		this.writing = {
			...this.writing,
			[place.path]: same ? { ...had } : { ...place, text }
		};
		this.#save();
	}
	/** The words so far: a file folded, a page reloaded lose none. */
	note(path: string, text: string) {
		if (!this.writing[path] || this.writing[path].text === text) return;
		this.writing[path].text = text;
		this.#save();
	}
	stop(path: string) {
		const rest = { ...this.writing };
		delete rest[path];
		this.writing = rest;
		this.#save();
	}
	say(remark: Writing, session: string | null) {
		const id = Math.random().toString(36).slice(2, 10);
		const { path, line, side, old, code, text } = remark;
		const version = versionOf(this.now?.diffs[path]);
		this.remarks = [
			...this.remarks,
			{ path, line, side, old, code, text, id, version, at: Date.now(), sent: null }
		];
		if (session) this.#session = session;
		this.stop(path);
	}
	/** Takes in what a machine said of the worktree. */
	take(changes: Changes) {
		const diffs = byPath(changes.diff);
		const cut = changes.truncated
			? changes.files.map((f) => f.path).filter((path) => !(path in diffs))
			: [];
		this.now = { base: changes.base, diffs, cut, at: Date.now() };
	}
	/** Reads the changes now; false when that did not work. */
	async read(): Promise<boolean> {
		try {
			const late = new Promise<null>((done) => setTimeout(() => done(null), READ_MS));
			const changes = await Promise.race([fetchWorktreeChanges(this.host, this.path), late]);
			if (changes) this.take(changes);
			return Boolean(changes);
		} catch {
			return false;
		}
	}
	/**
	 * The open remarks as Claude gets them, each against its file as it is.
	 *
	 * @param name - What the worktree is called.
	 * @param quoted - Lines quoted with each remark at most.
	 */
	message(name: string, quoted?: number): string {
		const { path, now, open: remarks } = this;
		return reviewMessage({ name, path, remarks, now }, quoted);
	}
	/** These went to Claude. */
	sent(ids: string[]) {
		const at = Date.now();
		this.remarks = this.remarks.map((r) => (ids.includes(r.id) ? { ...r, sent: at } : r));
		this.#goes = null;
		this.#save();
	}
	change(id: string, to: Partial<Pick<Remark, 'text' | 'sent'>>) {
		this.remarks = this.remarks.map((r) => (r.id === id ? { ...r, ...to } : r));
		this.#save();
	}
	drop(id: string) {
		this.remarks = this.remarks.filter((r) => r.id !== id);
		this.#save();
	}
	/** Everything seen and said is forgotten. */
	restart() {
		this.looked = {};
		this.remarks = [];
		this.writing = {};
		this.#goes = null;
		this.#save();
	}

	#save() {
		clearTimeout(this.#timer);
		this.#timer = setTimeout(() => {
			const kept: Kept = {
				looked: this.looked,
				remarks: $state.snapshot(this.remarks) as Remark[],
				writing: $state.snapshot(this.writing),
				session: this.#session,
				goes: this.#goes,
				at: Date.now()
			};
			void keep(START + this.name, kept);
		}, SAVE_MS);
	}
}

// eslint-disable-next-line svelte/prefer-svelte-reactivity
const open = new Map<string, Review>();
let swept = false;

/** Your review of the worktree at `path` on `host`. */
export function reviewOf(host: string, path: string): Review {
	const name = `${host}:${path}`;
	const had = open.get(name);
	if (had) return had;
	if (!swept) {
		swept = true;
		void sweep();
	}
	const review = new Review(name, host, path);
	open.set(name, review);
	return review;
}
async function sweep() {
	for (const name of await keptNames(START)) {
		const kept = await recallKept<Kept>(name);
		if (kept && Date.now() - kept.at > KEPT_MS) await forget(name);
	}
}

/** Each file's part of a diff, by its path. */
export const byPath = (diff: string): Record<string, string> =>
	Object.fromEntries(diffFiles(diff).map((f) => [f.path, f.text]));
