// The sizes columns were given, by the column's name: kept for this monitor,
// since what fits depends on it. A column that was never resized has none
// and follows its CSS.

import { monitor } from './monitor.svelte';
import { sizeOf } from './sizes';

type Kept = Record<string, number>;

function kept(): Kept {
	const all = Object.entries((monitor.of('sizes') as Kept | undefined) ?? {});
	return Object.fromEntries(all.filter(([, size]) => sizeOf(String(size)) !== undefined));
}

class Sizes {
	#rem = $state<Kept>({});

	constructor() {
		monitor.follow(() => (this.#rem = kept()));
	}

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
		monitor.keep('sizes', (was) => {
			const next = { ...(was as Kept | undefined) };
			for (const name of names) {
				const size = this.#rem[name];
				if (size === undefined) delete next[name];
				else next[name] = size;
			}
			return next;
		});
	}
}

export const sizes = new Sizes();
