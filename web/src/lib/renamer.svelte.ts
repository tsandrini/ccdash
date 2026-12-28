// Which session is being renamed, and doing it: `app/SessionDialogs.svelte`,
// mounted once in the shell, has the form.

import { Unauthorized } from './api/client';
import { renameSession, type Session } from './api/index';
import { live } from './live/store.svelte';
import { label } from './session';
import { told } from './told.svelte';

/** One time the form was opened. */
type Ask = { session: Session };

class Renamer {
	open = $state(false);
	/** What the form is, or was last, about. */
	ask = $state.raw<Ask | null>(null);
	/** Why the name was not taken: said in the form. */
	error = $state('');
	#sending = $state.raw<Ask | null>(null);
	/** The name typed in the open form is on its way. */
	busy = $derived(this.ask !== null && this.#sending === this.ask);

	show(session: Session) {
		this.ask = { session };
		this.error = '';
		this.open = true;
	}

	/** Gives the session another name; the form closes once the hub has it. */
	async rename(name: string) {
		const ask = this.ask;
		if (!ask || this.busy) return;
		/** Its form is still the one that is open: a slow answer may find another. */
		const open = () => this.open && this.ask === ask;
		this.#sending = ask;
		this.error = '';
		try {
			live.put((await renameSession(ask.session.id, name)).session);
			if (open()) this.open = false;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else if (open()) this.error = (e as Error).message;
			else told.say(`${label(ask.session)}: ${(e as Error).message}`, true);
		} finally {
			if (this.#sending === ask) this.#sending = null;
		}
	}
}

export const renamer = new Renamer();
