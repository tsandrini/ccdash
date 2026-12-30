// The worktrees every machine reports, kept once for the whole panel: the
// Worktrees area, a session's header, the cards in its chat and the side
// pane read the same list, loaded again when a machine reports a change.

import { access } from './access.svelte';
import { background, Unauthorized } from './api/client';
import { fetchWorkspace, fetchWorktrees, type WorkspaceView } from './api/index';
import type { HostWorktrees } from './api/types';
import { live } from './live/store.svelte';
import { workedNow, type Worked } from './worked';
import { copiesOf, type Copy } from './worktrees';

// NOTE: a machine names a session only while its turn changed a file there;
// for good the hub is to remember it (it keeps the sessions of each worktree)
const WORKED_KEY = 'ccdash.worked';
const remembered = (): Worked => {
	try {
		return JSON.parse(localStorage.getItem(WORKED_KEY) ?? '{}');
	} catch {
		return {};
	}
};

class Worktrees {
	hosts = $state<HostWorktrees[] | null>(null);
	failed = $state(false);
	/** Every machine's worktrees as copies; empty until loaded. */
	copies: Copy[] = $derived(
		copiesOf(this.hosts ?? []).map((c) => ({ ...c, worked: this.#worked[`${c.host}:${c.path}`] }))
	);
	#worked = $state.raw<Worked>(remembered());
	/** `live.worktrees.n` the list was last asked for. */
	#asked = -1;

	/** Loads the list unless it was asked for at this change count already. */
	async refresh(n: number) {
		if (n === this.#asked) return;
		this.#asked = n;
		await this.load();
	}

	#remember(hosts: HostWorktrees[]) {
		const now = workedNow(this.#worked, hosts);
		if (now === this.#worked) return;
		this.#worked = now;
		try {
			localStorage.setItem(WORKED_KEY, JSON.stringify(now));
		} catch {
			// a full store: known until the page is closed
		}
	}

	async load() {
		try {
			// NOTE: a machine's report asks again: only the first list is waited for
			const answer = this.hosts ? background(fetchWorktrees) : fetchWorktrees();
			this.hosts = (await answer).hosts;
			this.#remember(this.hosts);
			this.failed = false;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			this.failed = true;
			// NOTE: asked again at the next call, not only at the next change
			this.#asked = -1;
		}
	}
}

export const worktrees = new Worktrees();

/**
 * Keeps the shared list fresh while the calling component lives: loaded
 * once the panel is connected, and again whenever a machine reports its
 * worktrees changed. Call it while the component is set up.
 *
 * @returns The shared store.
 */
export function useWorktrees(): Worktrees {
	$effect(() => {
		const n = live.worktrees.n;
		// NOTE: read on a session's page too: nothing for a token without worktrees
		if (live.ready && access.can('worktrees:read')) worktrees.refresh(n);
	});
	return worktrees;
}

/** The sync's view is read again this often while a page shows it, for
 * what no update announces (a unit's pushes). */
const SYNC_POLL_MS = 30_000;

/**
 * The sync's view of the units (`GET /workspace`) while the calling
 * component lives and the hub syncs worktrees: where a worktree was
 * removed, and how machines without a copy stand with it. Read when a
 * machine reports its worktrees changed (the hub says so when a worktree
 * unit's state does), and every half minute.
 *
 * @returns An object whose `view` is the latest answer, null before the
 *   first and where the hub has no sync.
 */
export function useSyncView(): { readonly view: WorkspaceView | null } {
	let view = $state<WorkspaceView | null>(null);
	const load = async () => {
		if (document.visibilityState !== 'visible') return;
		try {
			view = await fetchWorkspace();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
		}
	};
	const on = $derived(
		live.ready && Boolean(live.hub?.features.worktree_sync) && access.can('workspace:read')
	);
	$effect(() => {
		void live.worktrees.n;
		if (on) load();
	});
	$effect(() => {
		if (!on) return;
		const timer = setInterval(() => background(load), SYNC_POLL_MS);
		return () => clearInterval(timer);
	});
	return {
		get view() {
			return view;
		}
	};
}
