// How this device lists the sessions in the pane: by project, by time or
// by what they want, with one line or two for a running one, and which
// projects are folded. A choice of the screen, kept in the browser.
import { browser } from '$app/env';
import { goto } from '$app/navigation';
import { page } from '$app/state';
import { viewOf } from './nav-views';
import { shell } from './shell.svelte';

/** The ways the list is laid out, as the pane offers them. */
export const LAYOUTS = ['projects', 'recent', 'attention'] as const;
export type Layout = (typeof LAYOUTS)[number];

type Stored = { layout: Layout; lines: 1 | 2; folds: Record<string, boolean> };

const KEY = 'ccdash.side';

/** What was kept; anything malformed is as it comes. */
function load(): Stored {
	const first: Stored = { layout: 'projects', lines: 2, folds: {} };
	if (!browser) return first;
	try {
		const raw = JSON.parse(localStorage.getItem(KEY) ?? '{}');
		const folds = Object.entries(raw?.folds ?? {}).filter(
			(e): e is [string, boolean] => typeof e[1] === 'boolean'
		);
		return {
			layout: LAYOUTS.find((l) => l === raw?.layout) ?? first.layout,
			lines: raw?.lines === 1 ? 1 : 2,
			folds: Object.fromEntries(folds)
		};
	} catch {
		return first;
	}
}

class Side {
	#s = $state<Stored>(load());
	/** What the list is searched for; not kept. */
	query = $state('');
	/** Where a phone's list was when a session was opened from it. */
	top = 0;

	constructor() {
		// NOTE: else another tab's next change would overwrite this one's
		if (browser)
			addEventListener('storage', (e) => {
				if (e.key === KEY) this.#s = load();
			});
	}

	get layout(): Layout {
		return this.#s.layout;
	}

	/** Lines of a running session: its title, or also what it does. */
	get lines(): 1 | 2 {
		return this.#s.lines;
	}

	/** What a click on a project's heading left; undefined as it comes. */
	folded(key: string): boolean | undefined {
		return this.#s.folds[key];
	}

	fold(key: string, folded: boolean) {
		this.set({ folds: { ...this.#s.folds, [key]: folded } });
	}

	set(changes: Partial<Stored>) {
		this.#s = { ...this.#s, ...changes };
		if (browser) localStorage.setItem(KEY, JSON.stringify(this.#s));
	}
}

export const side = new Side();

/** Searches the list for `text`, and brings it on the screen. */
export function findSession(text: string) {
	side.query = text;
	// NOTE: a view has its own pages in the pane, a phone has the list as a page
	if (shell.phone || viewOf(page.url.pathname)) goto('/sessions');
	if (!shell.phone && !shell.docked && !shell.peek) shell.togglePane();
}
