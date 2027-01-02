// How you like the large view of a review, on this monitor.
import { monitor } from './monitor.svelte';

type Kept = { tree: boolean; blanks: boolean };
const FIRST: Kept = { tree: true, blanks: true };

class ReviewTools {
	#now = $state<Kept>({ ...FIRST });
	constructor() {
		monitor.follow(() => Object.assign(this.#now, FIRST, monitor.of('review')));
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
		monitor.keep('review', (was) => ({ ...(was as Partial<Kept>), ...changes }));
	}
}
export const reviewTools = new ReviewTools();
