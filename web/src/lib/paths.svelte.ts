// Completing a path in a prompt: while one is typed, the session's machine
// is asked what is in the directory it names so far, and the names are
// offered. A directory is asked for once, at its slash, and narrowed here
// while its name is typed; only one with more names than an answer holds is
// asked for again. As in Neovim's completion nothing is picked until the
// writer picks, so Enter stays a new line.

import { background, Unauthorized } from './api/client';
import { fetchPaths, type PathEntry, type PathListing, type PathPlace } from './api/index';
import { live } from './live/store.svelte';
import { pathAt, rank, type TypedPath } from './paths';

/** How long an answer stands: a session makes files while its prompt is written. */
const FRESH_MS = 10_000;
/** Typing pauses this long before a long directory is asked for again. */
const PAUSE_MS = 120;

/** What a machine said of a directory, or why it said nothing. */
type Answer = { at: number; listing: PathListing | null; error: string };

/** One field's path completion. */
export class PathComplete {
	/** What is offered for the path at the cursor. */
	entries = $state.raw<PathEntry[]>([]);
	/** The directory holds more such names than are offered. */
	more = $state(false);
	/** Why nothing can be offered. */
	note = $state('');
	/** The picked row; -1 before the writer picks. */
	pick = $state(-1);
	/** Where the name being typed starts in the text; null while closed. */
	from = $state<number | null>(null);
	#typed: TypedPath | null = null;
	#answers: Record<string, Answer> = {};
	#asking = '';
	#timer: ReturnType<typeof setTimeout> | undefined;

	/**
	 * @param place - Where the field's paths start now; null where none are
	 *   completed (switched off, no machine, not allowed).
	 */
	constructor(readonly place: () => PathPlace | null) {}

	/** Whether there is something to show. */
	get open(): boolean {
		return this.from !== null && (this.entries.length > 0 || Boolean(this.note));
	}

	/**
	 * After a key put or took a character.
	 *
	 * @param text - The whole text.
	 * @param caret - Where the cursor is in it.
	 */
	typed(text: string, caret: number) {
		const place = this.place();
		const path = place && pathAt(text, caret);
		if (!place || !path) return this.close();
		this.#typed = path;
		this.pick = -1;
		this.#offer(place, path);
	}

	/** Nothing is offered until the next key. */
	close() {
		clearTimeout(this.#timer);
		this.#typed = null;
		this.#asking = '';
		this.#show(null);
	}

	/** Picks the next row, or with -1 the one before; around at the ends. */
	move(step: 1 | -1) {
		const count = this.entries.length;
		if (!count) return;
		this.pick = this.pick === -1 && step === -1 ? count - 1 : (this.pick + step + count) % count;
	}

	#key = (place: PathPlace, dir: string, name: string) =>
		JSON.stringify([place.session, place.host, place.workspace, dir, name]);

	#answer(place: PathPlace, dir: string, name: string): Answer | null {
		const answer = this.#answers[this.#key(place, dir, name)];
		return answer && Date.now() - answer.at < FRESH_MS ? answer : null;
	}

	/** Shows what is known for a path, and asks for what is not. */
	#offer(place: PathPlace, path: TypedPath) {
		const { dir, name } = path;
		// NOTE: an answer for `r` holds every name `re` may mean, unless it was cut
		let upTo = name.length;
		let known = this.#answer(place, dir, name);
		while (!known && upTo > 0) known = this.#answer(place, dir, name.slice(0, --upTo));
		this.#show(known);
		if (!known) this.#ask(place, dir, '');
		else if (known.listing?.more && upTo < name.length) this.#ask(place, dir, name, PAUSE_MS);
	}

	#show(answer: Answer | null) {
		const path = this.#typed;
		const picked = this.entries[this.pick]?.name;
		this.from = path?.from ?? null;
		this.entries = path && answer?.listing ? rank(answer.listing.entries, path.name) : [];
		this.more = Boolean(answer?.listing?.more);
		this.note = path && answer ? answer.error : '';
		this.pick = picked ? this.entries.findIndex((e) => e.name === picked) : -1;
	}

	#ask(place: PathPlace, dir: string, name: string, pause = 0) {
		const key = this.#key(place, dir, name);
		clearTimeout(this.#timer);
		if (this.#asking === key) return;
		this.#timer = setTimeout(async () => {
			this.#asking = key;
			const answer: Answer = { at: 0, listing: null, error: '' };
			try {
				answer.listing = await background(() => fetchPaths(place, dir, name));
			} catch (e) {
				if (e instanceof Unauthorized) live.needToken = true;
				else answer.error = (e as Error).message;
			}
			answer.at = Date.now();
			this.#keep(key, answer);
			if (this.#asking !== key) return;
			this.#asking = '';
			if (this.#typed) this.#offer(place, this.#typed);
		}, pause);
	}

	#keep(key: string, answer: Answer) {
		for (const [old, { at }] of Object.entries(this.#answers))
			if (Date.now() - at >= FRESH_MS) delete this.#answers[old];
		this.#answers[key] = answer;
	}
}
