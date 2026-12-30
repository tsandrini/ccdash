// What came of something done from a menu, whose row or button may be gone
// by then: a line over the foot of the page (`app/Told.svelte`), there for
// a moment.

/** How long it stays: a while at least, a long one until it is read. */
const SHOWN_MS = 6000;
const MS_PER_CHARACTER = 60;
const SHORT_MS = 1800;

class Told {
	/** What it says; nothing when empty. */
	text = $state('');
	/** It went wrong. */
	failed = $state(false);
	/** A word that something is done, gone again soon. */
	short = $state(false);
	#timer: ReturnType<typeof setTimeout> | undefined;

	/** Says it, in the place of what was said before. */
	say(text: string, failed = false) {
		clearTimeout(this.#timer);
		this.text = text;
		this.failed = failed;
		this.short = false;
		const ms = Math.max(SHOWN_MS, text.length * MS_PER_CHARACTER);
		this.#timer = setTimeout(() => this.clear(), ms);
	}

	/** Says in a word that something was done. */
	done(text: string) {
		this.say(text);
		this.short = true;
		clearTimeout(this.#timer);
		this.#timer = setTimeout(() => this.clear(), SHORT_MS);
	}

	clear() {
		clearTimeout(this.#timer);
		this.text = '';
	}
}

export const told = new Told();
