// The files of one session: what Claude showed you, what you sent, and
// what Claude looked at. The hub's list, so also from before what the chat
// has loaded.
import { access } from './access.svelte';
import { background } from './api/client';
import { fetchAttachments } from './api/index';
import type { Attachment } from './api/types';
import { pane } from './pane.svelte';

class SessionFiles {
	session = '';
	rows = $state<Attachment[]>([]);
	#picked = $state<string | null>(null);
	/** What Claude showed last when it was picked. */
	#newest = '';
	/** A recording or a video plays: it goes on while something else is in view. */
	playing = $state(false);
	#asked = '';

	/** The one you picked, kept with the session; null is the newest. */
	get picked(): string | null {
		return this.#picked;
	}
	set picked(id: string | null) {
		this.#picked = id;
		this.#newest = this.#shown();
		pane.aim(this.session, 'files', id && `${id} ${this.#newest}`);
	}

	/**
	 * Reads the list when something came since.
	 *
	 * @param session - The session.
	 * @param mark - Changes when there may be another file.
	 */
	want(session: string, mark: string) {
		if (session !== this.session) {
			this.session = session;
			this.rows = [];
			const [picked, newest] = (pane.target(session, 'files') ?? '').split(' ');
			this.#picked = picked || null;
			this.#newest = newest ?? '';
			this.playing = false;
		}
		const asked = `${session} ${mark}`;
		if (asked === this.#asked || !access.can('attachments:read')) return;
		this.#asked = asked;
		background(() => this.renew());
	}

	#shown = () => this.rows.find((a) => a.source === 'shown')?.id ?? '';

	/** Reads it again: the links in it run out. */
	async renew() {
		const of = this.session;
		const { attachments } = await fetchAttachments({ session: of });
		if (of !== this.session) return;
		this.rows = attachments.toSorted((a, b) => b.created_at - a.created_at);
		if (!this.#picked || this.#shown() === this.#newest) return;
		// NOTE: what Claude shows comes forward, not over something that plays
		if (this.playing) this.#newest = this.#shown();
		else this.picked = null;
	}
}
export const files = new SessionFiles();
