// How you like the large view of a review: kept by this browser.
import { browser } from '$app/env';

const KEY = 'ccdash.review';
type Kept = { tree: boolean; blanks: boolean };
const FIRST: Kept = { tree: true, blanks: true };

class ReviewTools {
	#now = $state<Kept>({ ...FIRST });
	constructor() {
		try {
			Object.assign(this.#now, JSON.parse((browser && localStorage.getItem(KEY)) || '{}'));
		} catch {
			// NOTE: what cannot be read is as it comes
		}
	}
	/** The files stand beside their diffs. */
	get tree() {
		return this.#now.tree;
	}
	set tree(tree) {
		this.#put({ tree });
	}
	/** A line that only differs in its spaces counts as changed. */
	get blanks() {
		return this.#now.blanks;
	}
	set blanks(blanks) {
		this.#put({ blanks });
	}
	#put(changes: Partial<Kept>) {
		Object.assign(this.#now, changes);
		if (browser) localStorage.setItem(KEY, JSON.stringify(this.#now));
	}
}
export const reviewTools = new ReviewTools();
