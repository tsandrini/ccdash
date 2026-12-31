// Which workspaces and machines the views show: a choice of this device,
// kept across pages and reloads like the theme. Not in the URL: every link
// without it (a card, a notification, the installed app's start page)
// would reset it.

import { browser } from '$app/env';
import type { Session } from './api/types';
import { live } from './live/store.svelte';

/** What is picked of each kind, by name; none picked is all of them. */
export type Scope = { ws: string[]; hosts: string[] };

const SCOPE_KEY = 'ccdash.scope';

/** The stored scope; missing or malformed is every workspace and machine. */
function load(): Scope {
	if (!browser) return { ws: [], hosts: [] };
	const names = (list: unknown) =>
		(Array.isArray(list) ? list : [list]).filter(
			(n): n is string => typeof n === 'string' && n !== ''
		);
	try {
		const raw = JSON.parse(localStorage.getItem(SCOPE_KEY) ?? 'null');
		// NOTE: `host` is from when only one machine could be picked
		return { ws: names(raw?.ws), hosts: names(raw?.hosts ?? raw?.host) };
	} catch {
		return { ws: [], hosts: [] };
	}
}

class ScopeState {
	// NOTE: `#kept` is the same: a teardown (`settle`) reads the state as it
	// was before the change it is of, and would write that back
	#kept: Scope = load();
	#stored = $state<Scope>(this.#kept);

	constructor() {
		// NOTE: else another tab's next change would overwrite this one's
		if (browser)
			addEventListener('storage', (e) => {
				if (e.key === SCOPE_KEY) this.#stored = this.#kept = load();
			});
	}

	/** Everything there is to pick from, in the order it is shown in. */
	get all(): Scope {
		return { ws: live.workspaces, hosts: live.hosts.map((h) => h.name) };
	}

	/** What is ticked, without what the hub no longer has (a renamed or
	 * removed directory, a forgotten machine; the API refuses unknown
	 * workspaces). */
	get picked(): Scope {
		return this.#known(this.#stored);
	}

	#known({ ws, hosts }: Scope): Scope {
		if (!live.ready) return { ws, hosts };
		const { all } = this;
		return {
			ws: ws.filter((n) => all.ws.includes(n)),
			hosts: hosts.filter((n) => all.hosts.includes(n))
		};
	}

	/** What the views are narrowed to. Each one ticked is everything, with
	 * the sessions that are in no workspace. */
	get current(): Scope {
		return this.#some(this.picked);
	}

	#some(picked: Scope): Scope {
		const { all } = this;
		const some = (kind: keyof Scope) =>
			live.ready && picked[kind].length === all[kind].length ? [] : picked[kind];
		return { ws: some('ws'), hosts: some('hosts') };
	}

	/** Something is not shown. */
	get narrowed(): boolean {
		return this.current.ws.length > 0 || this.current.hosts.length > 0;
	}

	/** The session is within the picked workspaces and machines. */
	covers(s: Session): boolean {
		const { ws, hosts } = this.current;
		return (
			(!ws.length || ws.includes(s.workspace ?? '')) && (!hosts.length || hosts.includes(s.host))
		);
	}

	/** `workspace=` and `host=` for API calls. */
	params(): { workspace?: string; host?: string } {
		const { ws, hosts } = this.current;
		return { workspace: ws.join(',') || undefined, host: hosts.join(',') || undefined };
	}

	/** Ticks `name`, or takes its tick away. */
	toggle(kind: keyof Scope, name: string) {
		const picked = this.picked[kind];
		this.set({ [kind]: this.all[kind].filter((n) => (n === name) !== picked.includes(n)) });
	}

	set(changes: Partial<Scope>) {
		this.#stored = this.#kept = { ...this.#known(this.#kept), ...changes };
		localStorage.setItem(SCOPE_KEY, JSON.stringify(this.#stored));
	}

	/** Lets go of the ticks once each one has one: a workspace made later
	 * would be the only one without. */
	settle() {
		this.set(this.#some(this.#known(this.#kept)));
	}

	/** Every workspace on every machine. */
	reset() {
		this.set({ ws: [], hosts: [] });
	}
}

export const scope = new ScopeState();
