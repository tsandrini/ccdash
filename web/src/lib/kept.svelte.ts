// What the hub's history holds, since when and how large: read once per
// visit of the panel, again when asked. The range picker shows where the
// history starts, Settings › History the rest.

import { access } from './access.svelte';
import { Unauthorized } from './api/client';
import { fetchKept } from './api/index';
import type { Kept } from './api/types';
import { live } from './live/store.svelte';

class KeptState {
	value = $state<Kept | null>(null);
	loading = $state(false);
	failed = $state('');
	#asked = false;

	/** Loads it unless it was loaded already. */
	want() {
		if (!this.#asked) this.load();
	}

	/**
	 * Loads it anew.
	 *
	 * @param measure - Have the hub read every table's size, which takes a
	 *   while on a large database.
	 */
	async load(measure = false) {
		// NOTE: the range picker asks on every page: nothing asked for a token without analytics
		const denied = access.why('analytics:read');
		if (denied !== undefined) return void (this.failed = denied);
		this.#asked = true;
		this.loading = true;
		try {
			this.value = await fetchKept(measure);
			this.failed = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			this.failed = e instanceof Error ? e.message : String(e);
			this.#asked = false;
		} finally {
			this.loading = false;
		}
	}
}

export const kept = new KeptState();
