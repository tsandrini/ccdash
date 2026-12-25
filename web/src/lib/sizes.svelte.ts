// The sizes columns were given, by the column's name: kept in this browser,
// one key each, since what fits depends on the screen. A column that was
// never resized has none and follows its CSS.

import { browser } from '$app/env';
import { sizeOf } from './sizes';

const KEY = 'ccdash.size.';

function kept(): Record<string, number> {
	if (!browser) return {};
	const sizes: Record<string, number> = {};
	for (const key of Object.keys(localStorage)) {
		const size = key.startsWith(KEY) ? sizeOf(localStorage.getItem(key)) : undefined;
		if (size !== undefined) sizes[key.slice(KEY.length)] = size;
	}
	return sizes;
}

class Sizes {
	#rem = $state<Record<string, number>>(kept());

	/** A column's size in rem; undefined, it follows its CSS. */
	of(name: string): number | undefined {
		return this.#rem[name];
	}

	/** Shows a size (undefined: the usual one) without keeping it, while it moves. */
	show(name: string, size: number | undefined) {
		if (size === undefined) delete this.#rem[name];
		else this.#rem[name] = Math.round(size * 1000) / 1000;
	}

	/** Keeps what columns show now, a usual size as none. */
	keep(...names: string[]) {
		for (const name of names) {
			const size = this.#rem[name];
			if (size === undefined) localStorage.removeItem(KEY + name);
			else localStorage.setItem(KEY + name, String(size));
		}
	}
}

export const sizes = new Sizes();
