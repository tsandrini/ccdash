// The Projects data, loaded per workspace scope and reloaded when notes
// change or a live session's claim moves (the board derives from both).

import { untrack } from 'svelte';
import { access } from './access.svelte';
import { background, Unauthorized } from './api/client';
import { fetchProjects } from './api/index';
import type { Projects, WorkspaceProjects } from './api/types';
import { live } from './live/store.svelte';

class ProjectsStore {
	data = $state<Projects | null>(null);
	error = $state('');
	loading = $state(false);
	#key = '';
	#timer: ReturnType<typeof setTimeout> | null = null;

	/** What the board derives its live part from. */
	get claimsSignature(): string {
		return live.list
			.filter((s) => s.activity !== 'gone' && s.claim)
			.map((s) => `${s.id}:${s.claim?.issue ?? ''}`)
			.sort()
			.join('|');
	}

	workspace(name: string): WorkspaceProjects | undefined {
		return this.data?.workspaces.find((w) => w.name === name);
	}

	/** Loads at once what is not here yet, again after a short pause;
	 * `workspace` as for the API. */
	schedule(workspace?: string) {
		if (this.#timer) clearTimeout(this.#timer);
		// NOTE: `untrack`: an effect that schedules does not follow the store
		const first = untrack(
			() => (workspace ?? '') !== this.#key || (!this.data && !this.loading && !this.error)
		);
		if (first) return void untrack(() => this.load(workspace));
		this.#timer = setTimeout(() => this.load(workspace), 300);
	}

	/** Loads again at once, for the scope it holds. */
	reload() {
		if (this.#timer) clearTimeout(this.#timer);
		return this.load(this.#key || undefined);
	}

	async load(workspace?: string) {
		// NOTE: read on other areas' pages too (Now, a session): nothing for a token without notes
		if (!access.can('notes:read')) return;
		const key = workspace ?? '';
		if (key !== this.#key) {
			this.#key = key;
			this.data = null;
		}
		this.loading = true;
		this.error = '';
		try {
			// NOTE: a note or a claim that changed asks again: only the first answer is waited for
			const get = () => fetchProjects({ workspace });
			const data = await (this.data ? background(get) : get());
			if (this.#key === key) this.data = data;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else this.error = (e as Error).message;
		} finally {
			this.loading = false;
		}
	}
}

export const projects = new ProjectsStore();
