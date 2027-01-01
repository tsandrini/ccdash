// What the browser's tab and the installed app say: how many sessions wait
// for you, before the page's own title and as the app's badge. The icon
// stays ccdash's own: a pinned tab gets the browser's dot by itself when its
// title changes.
//
// The tab of a dev server of the live stack (`just live`) also has a mark,
// so it is told from the others and from the deployed panel ("◆ ccdash
// real · Sessions · ccdash"). It comes from `vite.config.ts` and is empty in
// the build.

/**
 * A page's title as the tab has it.
 *
 * @param own - The title the page gave itself.
 * @param mark - What a dev server's titles start with; empty for none.
 * @param count - How many sessions wait; 0 says nothing.
 * @returns The title with both before it.
 *
 * @example
 * titled('Sessions · ccdash', '', 3) // '(3) Sessions · ccdash'
 * titled('Sessions · ccdash', '◆ ccdash real', 0) // '◆ ccdash real · Sessions · ccdash'
 */
export const titled = (own: string, mark: string, count: number): string =>
	`${count ? `(${count}) ` : ''}${mark ? `${mark} · ` : ''}${own}`;

/** Keeps the tab's title so, whichever page sets it. */
export class TabTitle {
	#mark: string;
	#count = 0;
	#own = '';
	/** The title as it was put: any other is a page's own. */
	#put: string | null = null;
	#observer: MutationObserver;

	/** @param mark - What every title starts with; empty for none. */
	constructor(mark: string) {
		this.#mark = mark;
		this.#observer = new MutationObserver(() => this.#apply());
		this.#observer.observe(document.head, { childList: true, subtree: true, characterData: true });
		this.#apply();
	}

	/** Says how many wait. */
	set count(count: number) {
		this.#count = count;
		this.#apply();
	}

	/** Leaves the titles to the pages again. */
	stop() {
		this.#observer.disconnect();
		document.title = this.#own;
	}

	#apply() {
		if (document.title !== this.#put) this.#own = document.title;
		const title = titled(this.#own, this.#mark, this.#count);
		if (title !== document.title) document.title = title;
		// NOTE: read back: the browser folds spaces, and the change is observed again
		this.#put = document.title;
	}
}

/**
 * The installed app's badge, where the system has one.
 *
 * @param count - What it says; 0 takes it away.
 */
export function badge(count: number) {
	// NOTE: refused in a page that is not installed: nothing to do about it
	navigator.setAppBadge?.(count).catch(() => {});
}
