// Files of a worktree read whole, for the lines around their changes: one
// at a time, when you ask for more of it, and again when it changed.

import { Unauthorized } from './api/client';
import { fetchWorktreeFile } from './api/index';
import { live } from './live/store.svelte';
import { hunksOf, type Hunk, type Row } from './review';
import { ALL, around, type Range } from './review-around';

/** `of` is the version it was asked for, `added` how many lines came
 * (null where nobody counted), `why` what it lacks. */
type Whole = { of: string; rows: Row[]; added: number | null; why: string };

export class Around {
	readonly host: string;
	readonly path: string;
	#whole = $state.raw<Record<string, Whole>>({});
	#shown = $state.raw<Record<string, Range[]>>({});
	#asked: Record<string, string> = {};

	constructor(host: string, path: string) {
		this.host = host;
		this.path = path;
	}
	/** Its machine can give a file whole. */
	get able(): boolean {
		return live.features(this.host).worktree_files;
	}
	shown(file: string): Range[] {
		return this.#shown[file] ?? [];
	}
	/** All of it shows. */
	all(file: string): boolean {
		return this.shown(file).includes(ALL);
	}
	show(file: string, range: Range) {
		// NOTE: one that failed is asked for again
		if (this.#whole[file]?.why) delete this.#asked[file];
		this.#shown = { ...this.#shown, [file]: [...this.shown(file), range] };
	}
	/** Only its changes again. */
	less(file: string) {
		const rest = { ...this.#shown };
		delete rest[file];
		this.#shown = rest;
	}
	/** How many lines a file brought that the first answer did not count:
	 * null while that is open, 0 for one without text. */
	added(file: string): number | null {
		return this.#whole[file]?.added ?? null;
	}
	/** Why there is no more of it; empty when there is, or it is still read. */
	why(file: string): string {
		return this.#whole[file]?.why ?? '';
	}
	/**
	 * Reads a file, unless it was read already as it is.
	 *
	 * @param version - Another one when the file changed.
	 */
	async want(file: string, version: string) {
		if (!this.able || this.#asked[file] === version) return;
		this.#asked[file] = version;
		const next: Whole = { of: version, rows: [], added: null, why: '' };
		try {
			const { files, diff, truncated } = await fetchWorktreeFile(this.host, this.path, file);
			if (truncated) next.why = 'This file is too long to show all of it.';
			else {
				next.rows = hunksOf(diff).flatMap((h) => h.rows);
				next.added = files[0]?.added ?? 0;
			}
			if (!truncated && !next.rows.length) next.why = 'It has no text to show.';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			next.why = e instanceof Error ? e.message : String(e);
		}
		// NOTE: it changed meanwhile, and that one is on its way
		if (this.#asked[file] === version) this.#whole = { ...this.#whole, [file]: next };
	}
	/**
	 * What of a file shows now. The version read before stays until the next
	 * one is here.
	 *
	 * @param diff - Its changes as git gave them; empty for a file whose
	 *   part was cut off.
	 * @param also - Lines that show without being asked for.
	 * @returns The hunks, and how many lines come after them; null where
	 *   nobody knows yet.
	 */
	hunks(file: string, diff: string, also: Range[]): { hunks: Hunk[]; rest: number | null } {
		const git = hunksOf(diff);
		const shown = [...this.shown(file), ...also];
		const rows = this.#whole[file]?.rows ?? [];
		if (!rows.length || (diff && !shown.length)) return { hunks: git, rest: null };
		return around(rows, shown, git);
	}
}
