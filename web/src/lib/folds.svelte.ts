// Which groups of settings this device keeps folded. A group is open, or
// follows the setting that switches its subject on, until its heading is
// clicked; what the click left is kept here, in the browser.
import { browser } from '$app/env';

const KEY = 'ccdash.settings.folds';

function read(): Record<string, boolean> {
	if (!browser) return {};
	try {
		const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? '{}');
		if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
		return Object.fromEntries(
			Object.entries(raw).filter((e): e is [string, boolean] => typeof e[1] === 'boolean')
		);
	} catch {
		return {};
	}
}

class Folds {
	#all = $state<Record<string, boolean>>(read());

	/**
	 * What a click on a group's heading left.
	 *
	 * @param id - the group's name
	 * @returns `true` folded, `false` open, `undefined` as the group comes
	 */
	of(id: string): boolean | undefined {
		return this.#all[id];
	}

	/**
	 * Keeps a group folded or open on this device.
	 *
	 * @param id - the group's name
	 * @param folded - `undefined` lets the group be as it comes again
	 */
	set(id: string, folded: boolean | undefined) {
		const all = { ...this.#all };
		if (folded === undefined) delete all[id];
		else all[id] = folded;
		this.#all = all;
		if (browser) localStorage.setItem(KEY, JSON.stringify(all));
	}
}

export const folds = new Folds();
