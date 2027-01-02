// What you left open in each session: this tab's own, so two tabs of one
// session show different things. A session the tab has not had yet starts as
// it was last left on this monitor.

import { browser } from '$app/env';
import { monitor } from './monitor.svelte';

/** Sessions that are remembered; the longest untouched go first. */
const KEPT = 40;
type Dated<T> = Record<string, T & { at: number }>;

export class PerSession<T extends object> {
	#name: string;

	/** @param name - What it is kept under, for the monitor and for the tab. */
	constructor(name: 'docks' | 'panes') {
		this.#name = name;
	}

	#tab(): Dated<T> {
		try {
			return JSON.parse((browser && sessionStorage.getItem(this.#key)) || '{}') ?? {};
		} catch {
			return {};
		}
	}
	get #key() {
		return `ccdash.${this.#name}`;
	}

	/** How a session was left; undefined for one never touched. */
	of(session: string): (T & { at: number }) | undefined {
		return this.#tab()[session] ?? (monitor.of(this.#name) as Dated<T> | undefined)?.[session];
	}

	/** Keeps how a session is left. */
	put(session: string, value: T) {
		if (!browser) return;
		const add = (was: unknown) =>
			Object.fromEntries(
				Object.entries({ ...(was as Dated<T>), [session]: { ...value, at: Date.now() } })
					.sort(([, a], [, b]) => b.at - a.at)
					.slice(0, KEPT)
			);
		monitor.keep(this.#name, add);
		try {
			sessionStorage.setItem(this.#key, JSON.stringify(add(this.#tab())));
		} catch {
			// a full store: the monitor's is taken instead
		}
	}
}
