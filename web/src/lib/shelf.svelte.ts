// The Projects page as a hand arranged it: the projects pinned, the order
// given to a workspace's others, and those made small. Kept on the hub,
// the same on every device (`projects.*` of the shared settings).

import { access } from './access.svelte.js';
import { isIn, put, rearranged } from './project-order';
import { shared } from './settings.svelte.js';
import { told } from './told.svelte';

const PINNED = 'projects.pinned';
const ORDER = 'projects.order';
const SMALL = 'projects.small';

class Shelf {
	/** Why this device arranges nothing; undefined when it may. */
	get why(): string | undefined {
		return access.why('settings:write');
	}
	get pins(): string[] {
		return shared.get<string[]>(PINNED);
	}
	get #order(): string[] {
		return shared.get<string[]>(ORDER);
	}
	get #small(): string[] {
		return shared.get<string[]>(SMALL);
	}
	/** The order of a workspace's projects given by hand; empty: none. */
	order(ws: string): string[] {
		return this.#order.filter((key) => isIn(ws, key));
	}
	/** A hand ordered some, or made some small. */
	get sorted(): boolean {
		return this.#order.length > 0 || this.#small.length > 0;
	}
	/** Whether a hand made it small, however lately it was touched. */
	isSmall(key: string): boolean {
		return this.#small.includes(key);
	}

	async #keep(key: string, list: string[]) {
		const had = shared.get<string[]>(key);
		if (had.length === list.length && had.every((k, i) => k === list[i])) return;
		if (!(await shared.set(key, list)))
			told.say(shared.errors[key] ?? 'The hub did not take the order.', true);
	}

	/** Pins it, before another pinned one or at the end. */
	pin(key: string, before: string | null = null) {
		void this.#keep(PINNED, put(this.pins, key, before));
	}
	unpin(key: string) {
		void this.#keep(
			PINNED,
			this.pins.filter((k) => k !== key)
		);
	}
	/** Small until something goes on there, or until it is made large again. */
	shrink(key: string) {
		void this.#keep(SMALL, put(this.#small, key, null));
		void this.#keep(
			ORDER,
			this.#order.filter((k) => k !== key)
		);
	}
	/** Gives a workspace's large projects this order. */
	arrange(ws: string, keys: string[]) {
		void this.#keep(ORDER, rearranged(this.#order, ws, keys));
		void this.#keep(
			SMALL,
			this.#small.filter((k) => !keys.includes(k))
		);
	}
	/** Back to the latest first, and small by age alone. */
	forget() {
		void this.#keep(ORDER, []);
		void this.#keep(SMALL, []);
	}
}
export const shelf = new Shelf();
