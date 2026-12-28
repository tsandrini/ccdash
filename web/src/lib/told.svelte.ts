// What came of something done from a menu, whose row or button may be gone
// by then: a line over the foot of the page (`app/Told.svelte`), there for
// a moment.

const SHOWN_MS = 6000;

class Told {
	/** What it says; nothing when empty. */
	text = $state('');
	/** It went wrong. */
	failed = $state(false);
	#timer: ReturnType<typeof setTimeout> | undefined;

	/** Says it, in the place of what was said before. */
	say(text: string, failed = false) {
		clearTimeout(this.#timer);
		this.text = text;
		this.failed = failed;
		this.#timer = setTimeout(() => this.clear(), SHOWN_MS);
	}

	clear() {
		clearTimeout(this.#timer);
		this.text = '';
	}
}

export const told = new Told();
