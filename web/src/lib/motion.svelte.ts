// How much moves: a setting of the device (`prefs.motion`), and never more
// than the system asks for. The CSS reads it from `data-motion` on the
// document (`layout.css`); what moves from a script asks here.

import { MediaQuery } from 'svelte/reactivity';
import { activity } from './activity.svelte';
import { prefs, type Motion } from './prefs.svelte';

class MotionState {
	#less = new MediaQuery('(prefers-reduced-motion: reduce)');

	/** What applies here now. */
	get level(): Motion {
		return prefs.motion === 'normal' && this.#less.current ? 'reduced' : prefs.motion;
	}
	/** Nothing changes its place: at most it fades. */
	get still(): boolean {
		return this.level !== 'normal';
	}
	/** The length of something that moves: none where nothing does. */
	ms(length: number): number {
		return this.still ? 0 : length;
	}
	/** The length of something that only fades. */
	fade(length: number): number {
		return this.level === 'none' ? 0 : length;
	}
}
export const motion = new MotionState();

/** A page waits for its content this long before it is shown without. */
const WAIT_MS = 220;
let coming: Promise<unknown> | null = null;

/** The page's content is on its way: the last page stays until it is here.
 * NOTE: only for what no request of the API client brings (`activity`). */
export function arriving(content: Promise<unknown>) {
	coming = content;
	void content.finally(() => {
		if (coming === content) coming = null;
	});
}

/**
 * Turns one page into the next: the old one stays until the new one has its
 * content, then one fades into the other. Without it (switched off, or a
 * browser that cannot) the page changes at once.
 *
 * @param change - Shows the new page; done when it is in the document.
 * @returns Whether it was done here; when not, `change` was not called.
 */
export function turnPage(change: () => Promise<unknown>): boolean {
	if (motion.level === 'none' || !document.startViewTransition || document.hidden) return false;
	const turn = document.startViewTransition(async () => {
		await change();
		// NOTE: a timer, not a frame: nothing is drawn until this is done
		await Promise.race([
			Promise.all([coming, activity.rest()]),
			new Promise((late) => setTimeout(late, WAIT_MS))
		]);
		await new Promise((drawn) => setTimeout(drawn));
	});
	// NOTE: the next page may come before this one is done; that is no error
	turn.ready.catch(() => {});
	turn.finished.catch(() => {});
	turn.updateCallbackDone.catch(() => {});
	return true;
}
