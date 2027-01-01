// What wants the owner in the areas behind a view of the rail (or the
// phone's More): the view carries the sum, so an area out of sight can
// still say that it needs something.

import { access } from './access.svelte';
import { fetchSync, fetchWorkspace } from './api/index';
import { live } from './live/store.svelte';
import { ATTENTION } from './workspace';

class Attention {
	/** Units of the workspace sync that are stuck on a decision. */
	units = $state.raw<string[]>([]);
	/** How many those are. */
	readonly workspace = $derived(this.units.length);
	/** Conflicts in Claude's own state. */
	state = $state(0);

	/** Reads both again; a sync that is off or cannot be read counts nothing. */
	async load(): Promise<void> {
		const [ws, sync] = await Promise.allSettled([
			live.hub?.features.workspace && access.can('workspace:read') ? fetchWorkspace() : null,
			live.anyHost('sync') && access.can('sync:read') ? fetchSync() : null
		]);
		const view = ws.status === 'fulfilled' && ws.value?.enabled ? ws.value : null;
		this.units = (view?.units ?? [])
			.filter((u) => Object.values(u.hosts).some((s) => ATTENTION.includes(s.state)))
			.map((u) => u.unit);
		this.state = sync.status === 'fulfilled' ? (sync.value?.conflicts.length ?? 0) : 0;
	}
}

export const attention = new Attention();
