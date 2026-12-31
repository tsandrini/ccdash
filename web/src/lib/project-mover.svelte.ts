// Putting a session under another project: the dialog is in the shell
// (`app/ProjectDialog.svelte`), so that it stays when the row it was
// opened from goes.

import { Unauthorized } from './api/client';
import { fetchTargets, setSessionProject } from './api/index';
import type { LaunchTarget, Session } from './api/types';
import { live } from './live/store.svelte';
import { label } from './session';
import { told } from './told.svelte';

class ProjectMover {
	open = $state(false);
	/** The session as it was when the dialog opened. */
	asked = $state.raw<Session | null>(null);
	/** What the machines have, read once each time it opens. */
	targets = $state.raw<LaunchTarget[] | null>(null);
	busy = $state(false);
	/** Why the projects cannot be listed, or it was not moved. */
	error = $state('');

	async show(session: Session) {
		this.asked = session;
		this.targets = null;
		this.error = '';
		this.open = true;
		try {
			const { hosts } = await fetchTargets();
			if (this.asked === session) this.targets = hosts;
		} catch (e) {
			if (this.asked === session) this.#failed(e);
		}
	}

	/**
	 * Moves it; the dialog closes once that is done.
	 *
	 * @param project - Its project from now on; null lets its directory say.
	 */
	async move(project: string | null) {
		const session = this.asked;
		if (!session || this.busy) return;
		this.busy = true;
		this.error = '';
		try {
			const moved = (await setSessionProject(session.id, project)).session;
			live.put(moved);
			if (this.asked === session) this.open = false;
			told.say(
				moved.project
					? `${label(moved)} is in ${moved.project} now.`
					: `${label(moved)} is in no project now.`
			);
		} catch (e) {
			if (this.asked === session && this.open) this.#failed(e);
			else told.say(`${label(session)}: ${(e as Error).message}`, true);
		} finally {
			this.busy = false;
		}
	}

	#failed(e: unknown) {
		if (e instanceof Unauthorized) live.needToken = true;
		else this.error = (e as Error).message;
	}
}

export const projectMover = new ProjectMover();
