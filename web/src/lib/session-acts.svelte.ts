// Doing what `actions.ts` lists, from wherever it was picked: one that asks
// first opens the dialog in the shell (`app/SessionDialogs.svelte`), so that
// it stays when the session's row goes; what came of it is `told`.

import { SvelteSet } from 'svelte/reactivity';
import type { SessionAction } from './actions';
import { Unauthorized } from './api/client';
import type { Session } from './api/types';
import { live } from './live/store.svelte';
import { label } from './session';
import { told } from './told.svelte';

class SessionActs {
	/** What waits for a yes; it stays while its dialog fades. */
	asked = $state.raw<{ action: SessionAction; session: Session } | null>(null);
	asking = $state(false);
	/** Why what was asked for did not work: said in the dialog. */
	error = $state('');
	/** The sessions something is being done to: a machine may take its time. */
	#running = new SvelteSet<string>();

	/** Whether something is being done to a session. */
	busy(id: string): boolean {
		return this.#running.has(id);
	}

	/** Does it, or asks first. */
	start(action: SessionAction, session: Session) {
		// NOTE: whatever is being done to it: a form does not wait for that
		if (action.opens) return void action.run(live.sessions.get(session.id) ?? session);
		this.error = '';
		this.asked = { action, session };
		if (action.confirm) this.asking = true;
		else void this.run();
	}

	/** Does what was asked for. */
	async run() {
		const ask = this.asked;
		if (!ask) return;
		const { action, session } = ask;
		if (this.busy(session.id))
			return told.say(`${label(session)}: still at what you asked for before.`);
		/** Its dialog is still the one that is open. */
		const open = () => this.asking && this.asked === ask;
		this.#running.add(session.id);
		this.error = '';
		try {
			// NOTE: the hub may have told more of it since the menu opened
			const said = await action.run(live.sessions.get(session.id) ?? session);
			if (open()) this.asking = false;
			if (said) told.say(said);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else if (open()) this.error = (e as Error).message;
			else told.say(`${label(session)}: ${(e as Error).message}`, true);
		} finally {
			this.#running.delete(session.id);
		}
	}
}

export const acts = new SessionActs();
