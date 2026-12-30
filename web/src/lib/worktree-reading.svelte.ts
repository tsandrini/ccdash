// What a worktree holds that its base checkout lacks, read on its machine
// when that reports a change: never on a timer, and once more after a change
// that came while a reading was on its way.

import { Unauthorized } from './api/client';
import { fetchWorktreeChanges } from './api/index';
import type { Changes } from './api/types';
import { live } from './live/store.svelte';

/** A refused reading is asked again: a machine that just linked may not
 * answer its first request. */
const RETRY_MS = 3000;
const RETRIES = 2;

export class Reading {
	readonly host: string;
	readonly path: string;
	changes = $state.raw<Changes | null>(null);
	loading = $state(false);
	error = $state('');
	#again = false;
	#retries = 0;
	#timer: ReturnType<typeof setTimeout> | undefined;
	#over = false;

	constructor(host: string, path: string) {
		this.host = host;
		this.path = path;
	}
	get offline(): boolean {
		return !live.connected(this.host);
	}
	async read() {
		if (this.offline || this.#over) return;
		if (this.loading) {
			this.#again = true;
			return;
		}
		this.loading = true;
		try {
			const next = await fetchWorktreeChanges(this.host, this.path);
			const was = this.changes;
			// NOTE: an answer that says the same leaves the open files as they are
			if (
				!was ||
				was.diff !== next.diff ||
				JSON.stringify(was.files) !== JSON.stringify(next.files)
			)
				this.changes = next;
			this.error = '';
			this.#retries = 0;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else this.error = e instanceof Error ? e.message : String(e);
			if (this.#retries++ < RETRIES) this.#timer = setTimeout(() => void this.read(), RETRY_MS);
		} finally {
			this.loading = false;
		}
		if (this.#again) {
			this.#again = false;
			void this.read();
		}
	}
	/** Nobody looks at it any more. */
	stop() {
		this.#over = true;
		clearTimeout(this.#timer);
	}
}
