// The shell's shape on this screen. The rail and its pane are one idea in
// four sizes: from 1024 px the pane stands beside the rail, on a tablet
// held upright it slides over the page, and on a phone the rail lies at the
// bottom as a tab bar and the pane is a sheet.

import { tick } from 'svelte';
import { MediaQuery } from 'svelte/reactivity';
import { prefs } from './prefs.svelte';
import { asideOf, type Aside } from './shell-aside';

class Shell {
	#phone = new MediaQuery('max-width: 767.98px', false);
	#roomy = new MediaQuery('min-width: 1024px', true);
	#wide = new MediaQuery('min-width: 1280px', true);
	#portrait = new MediaQuery('orientation: portrait', false);
	#opener: Element | null = null;
	/** The pane is over the page (a tablet) or in a sheet (a phone). */
	peek = $state(false);

	get phone(): boolean {
		return this.#phone.current;
	}

	/** The pane stands beside the page. */
	get docked(): boolean {
		return this.#roomy.current && prefs.sidebar;
	}

	/** Where a page's own side pane goes on this screen. */
	get aside(): Aside {
		return asideOf(
			{
				roomy: this.#roomy.current,
				wide: this.#wide.current,
				portrait: this.#portrait.current
			},
			prefs.sidebar
		);
	}

	/** Room in the page for two columns: a list and what is picked in it. */
	get split(): boolean {
		return this.#wide.current || (this.#roomy.current && !prefs.sidebar);
	}

	/** The size the shell has; a pane that is open does not outlive it. */
	get size(): 'phone' | 'tablet' | 'roomy' {
		return this.phone ? 'phone' : this.#roomy.current ? 'roomy' : 'tablet';
	}

	/** Shows the pane, or puts it away, the way this screen has it. */
	togglePane() {
		if (this.#roomy.current) prefs.setSidebar(!prefs.sidebar);
		else if (this.peek) this.closePane();
		else {
			this.#opener = document.activeElement;
			this.peek = true;
		}
	}

	/** Closes the pane over the page and gives the focus back. */
	closePane() {
		this.peek = false;
		void tick().then(() => this.#opener instanceof HTMLElement && this.#opener.focus());
	}
}

export const shell = new Shell();
