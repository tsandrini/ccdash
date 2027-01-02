// How the pane lists the sessions on this monitor: by project, by time or
// by what they want, with one line or two for a running one, and which
// projects are folded.
import { goto } from '$app/navigation';
import { page } from '$app/state';
import { monitor } from './monitor.svelte';
import { viewOf } from './nav-views';
import { shell } from './shell.svelte';

/** The ways the list is laid out, as the pane offers them. */
export const LAYOUTS = ['projects', 'recent', 'attention'] as const;
export type Layout = (typeof LAYOUTS)[number];

type Stored = { layout: Layout; lines: 1 | 2; folds: Record<string, boolean> };

/** What is kept for this monitor; anything malformed is as it comes. */
function load(): Stored {
	const raw = (monitor.of('side') ?? {}) as Partial<Record<keyof Stored, unknown>>;
	const folds = Object.entries(raw.folds ?? {}).filter(
		(e): e is [string, boolean] => typeof e[1] === 'boolean'
	);
	return {
		layout: LAYOUTS.find((l) => l === raw.layout) ?? 'projects',
		lines: raw.lines === 1 ? 1 : 2,
		folds: Object.fromEntries(folds)
	};
}

class Side {
	#s = $state<Stored>({ layout: 'projects', lines: 2, folds: {} });
	/** What the list is searched for; not kept. */
	query = $state('');
	/** Where a phone's list was when a session was opened from it. */
	top = 0;

	constructor() {
		monitor.follow(() => (this.#s = load()));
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
		const folds = { ...this.#s.folds, [key]: folded };
		this.#s = { ...this.#s, folds };
		// NOTE: what another window folded meanwhile stays
		this.#keep((was) => ({ ...was, folds: { ...was?.folds, [key]: folded } }));
	}

	set(changes: Partial<Omit<Stored, 'folds'>>) {
		this.#s = { ...this.#s, ...changes };
		this.#keep((was) => ({ ...was, ...changes }));
	}
	#keep(change: (was: Partial<Stored> | undefined) => Partial<Stored>) {
		monitor.keep('side', (was) => change(was as Partial<Stored> | undefined));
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
