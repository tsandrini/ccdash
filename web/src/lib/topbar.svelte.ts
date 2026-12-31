// What the page puts into the bar above it. The bar has the same places on
// every page: the name with what there is to say of it, its views, the one
// button used most there, and last of all "Actions", which the shell draws
// itself (`shell/Actions.svelte`). A page fills them with `shell/PageHead`
// and `shell/InBar`; one that needs the whole bar but for "Actions" (a
// session) sets `content`. A table's search, filters and columns stay with
// the table, so that it is the same one wherever it stands.

import type { Snippet } from 'svelte';
import type { Menu } from './menu';

/** The places in the bar, in their order. `find` is the search of a page
 * that is no table; `end` is after "Actions", for what shows and hides the
 * panel at that side of the page. */
export type Place = 'head' | 'views' | 'find' | 'main' | 'end';

type Part = { place: Place; content: Snippet };
type Build = () => Menu | null;

class TopBar {
	/** The bar up to "Actions", in place of the parts. */
	content = $state.raw<Snippet | null>(null);
	/** What "Actions" offers, asked when it opens. */
	menu = $state.raw<Build | null>(null);
	// NOTE: the lists proper. An effect's teardown reads a state as it was
	// before the change: the parts of the page just opened would be lost.
	#all: Part[] = [];
	#menus: Build[] = [];
	#parts = $state.raw<Part[]>([]);

	/** What stands in `place`, in the order it was put there. */
	in(place: Place): Snippet[] {
		return this.#parts.filter((p) => p.place === place).map((p) => p.content);
	}

	/**
	 * Puts something into the bar.
	 *
	 * @returns Takes it out again.
	 */
	put(place: Place, content: Snippet): () => void {
		const part = { place, content };
		this.#set([...this.#all, part]);
		return () => this.#set(this.#all.filter((p) => p !== part));
	}

	/**
	 * Says what can be done with what the page shows.
	 *
	 * @returns Takes it back.
	 */
	offer(build: Build): () => void {
		this.#offered([...this.#menus, build]);
		return () => this.#offered(this.#menus.filter((m) => m !== build));
	}

	#set(parts: Part[]) {
		this.#all = parts;
		this.#parts = parts;
	}

	#offered(menus: Build[]) {
		this.#menus = menus;
		this.menu = menus.at(-1) ?? null;
	}
}
export const topbar = new TopBar();
