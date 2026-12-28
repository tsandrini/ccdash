// The proposals that wait for the owner: drafts of sessions and machines
// on the hub's instructions and skills. Read with the entries, again when
// one changes, and shared by what shows them: a session's page, the lines
// in its chat, Now and the Harness area's count.

import { access } from './access.svelte';
import { ApiError } from './api/errors';
import { background, Unauthorized } from './api/client';
import { fetchHarness, fetchHarnessEntry } from './api/index';
import type { HarnessEntry, HarnessView } from './api/types';
import { live } from './live/store.svelte';
import { waitingIn, type Waiting } from './proposals';

/** What a card holds of its own. Kept here: a card goes and comes back
 * with the tab, with something the session asks for, and with a merge. */
export class Card {
	folded = $state(false);
	noteOpen = $state(false);
	note = $state('');

	constructor(folded: boolean) {
		this.folded = folded;
	}
}

class Proposals {
	/** The hub's entries; null until they were read, and for a key that may
	 * not read them. */
	entries = $state.raw<HarnessEntry[] | null>(null);
	/** The entries a line in a chat asked for, by id: null for one that is
	 * not there or out of sight. */
	#views = $state.raw<Record<number, HarnessView | null>>({});
	#asked = new Set<number>();
	/** Counts what is asked: an answer that another one overtook is dropped. */
	#turn = 0;
	#latest = new Map<number | 'entries', number>();
	#cards = new Map<string, Card>();

	/** What waits, the longest first. */
	readonly waiting: Waiting[] = $derived(waitingIn(this.entries ?? []));

	/** What waits of one session, and of those whose chat it goes on with. */
	of(session: string): Waiting[] {
		const ids = [session];
		for (let id = live.sessions.get(session)?.continues; id && !ids.includes(id);) {
			ids.push(id);
			id = live.sessions.get(id)?.continues;
		}
		return this.waiting.filter(
			({ draft }) => draft.origin.kind === 'session' && ids.includes(draft.origin.detail ?? '')
		);
	}

	/** What the card of a proposal holds; `folded` is how it starts. A merge
	 * gives the draft another number and leaves when it was made. */
	card({ entry, draft }: Waiting, folded: boolean): Card {
		const key = `${entry.id}/${draft.created_at}`;
		let card = this.#cards.get(key);
		if (!card) this.#cards.set(key, (card = new Card(folded)));
		return card;
	}

	/** An entry with its versions, for what became of a proposal; undefined
	 * while it is read. */
	view(id: number): HarnessView | null | undefined {
		return this.#views[id];
	}

	/** Reads an entry for `view`, once; it is read again with every change. */
	want(id: number) {
		if (this.#asked.has(id) || !access.can('harness:read')) return;
		this.#asked.add(id);
		void this.#read(id);
	}

	/** Whether the answer to `turn` is still the newest one asked for. */
	#newest(what: number | 'entries', turn: number): boolean {
		return this.#latest.get(what) === turn;
	}

	#begin(what: number | 'entries'): number {
		this.#turn += 1;
		this.#latest.set(what, this.#turn);
		return this.#turn;
	}

	async #read(id: number) {
		const turn = this.#begin(id);
		try {
			const view = await background(() => fetchHarnessEntry(id));
			if (this.#newest(id, turn)) this.#views = { ...this.#views, [id]: view };
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			// NOTE: any other failure leaves what is shown, or that it is being read
			else if (e instanceof ApiError && e.status === 404 && this.#newest(id, turn))
				this.#views = { ...this.#views, [id]: null };
		}
	}

	/** Reads the entries again, and those the chats asked for. */
	async load(): Promise<void> {
		const turn = this.#begin('entries');
		if (!access.can('harness:read')) {
			this.entries = null;
			this.#views = {};
			this.#asked.clear();
			return;
		}
		const views = [...this.#asked].map((id) => this.#read(id));
		try {
			const { entries } = await background(() => fetchHarness());
			if (this.#newest('entries', turn)) this.entries = entries;
		} catch (e) {
			// NOTE: what is shown stays; the area's own page says what failed
			if (e instanceof Unauthorized) live.needToken = true;
		}
		await Promise.all(views);
	}
}

export const proposals = new Proposals();
