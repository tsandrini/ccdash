// Giving something another name, a session or a shell: the form is in the
// shell (`app/RenameDialog.svelte`), so that it stays when the row it was
// opened from goes.

import type { Permission } from './api/types';
import { Unauthorized } from './api/client';
import { live } from './live/store.svelte';
import { told } from './told.svelte';

/** What is renamed. */
export type Renaming = {
	/** The form's title: "Rename the session". */
	title: string;
	/** What to know about it, under the title. */
	hint: string;
	/** What it is called now. */
	now: string;
	/** How long a name may be. */
	max: number;
	/** The permission it needs. */
	needs: Permission;
	/** Gives it the name; throws why it was not taken. */
	save: (name: string) => Promise<unknown>;
};

class Renamer {
	open = $state(false);
	/** What the form is, or was last, about: another object every time it opens. */
	asked = $state.raw<Renaming | null>(null);
	/** Why the name was not taken: said in the form. */
	error = $state('');
	#sending = $state.raw<Renaming | null>(null);
	/** The name typed in the open form is on its way. */
	busy = $derived(this.asked !== null && this.#sending === this.asked);

	show(what: Renaming) {
		this.asked = { ...what };
		this.error = '';
		this.open = true;
	}

	/** Gives it another name; the form closes once that is done. */
	async rename(name: string) {
		const asked = this.asked;
		if (!asked || this.busy) return;
		/** Its form is still the one that is open: a slow answer may find another. */
		const open = () => this.open && this.asked === asked;
		this.#sending = asked;
		this.error = '';
		try {
			await asked.save(name);
			if (open()) this.open = false;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else if (open()) this.error = (e as Error).message;
			else told.say(`${asked.now}: ${(e as Error).message}`, true);
		} finally {
			if (this.#sending === asked) this.#sending = null;
		}
	}
}

export const renamer = new Renamer();
