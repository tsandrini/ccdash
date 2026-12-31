// The loaded conversation of the open session page: pages of exchanges,
// the totals, process samples and messages; refreshed when the live
// session changes.

import { tick } from 'svelte';
import { Unauthorized } from '#lib/api/client.js';
import {
	fetchSession,
	type Exchange,
	type Message,
	type Session,
	type Stats
} from '#lib/api/index.js';
import { live } from '#lib/live/store.svelte.js';

export const PAGE = 10;

export class Convo {
	id: string;
	exchanges = $state<Exchange[]>([]);
	more = $state(false);
	/** What came before the first exchange is past the age texts are kept for. */
	textsGone = $state(false);
	stats = $state<Stats | null>(null);
	resources = $state<[number, number, number][] | null>(null);
	messages = $state<Message[]>([]);
	loaded = $state(false);
	loading = $state(false);
	/** Earlier exchanges could not be loaded: they wait to be asked for again. */
	stuck = $state(false);
	/** True when the session is unknown to the hub. */
	missing = $state(false);
	/** The session as the page fetched it: an ended one comes from history. */
	session = $state<Session | null>(null);
	/** Bumped when a load changed the exchanges, for scroll handling. */
	changed = $state<{ mode: Mode; n: number }>({ mode: 'initial', n: 0 });
	#timer: ReturnType<typeof setTimeout> | null = null;

	constructor(id: string) {
		this.id = id;
	}

	/** Refetches the newest exchanges at most once a second. */
	scheduleRefresh() {
		if (this.#timer) return;
		this.#timer = setTimeout(() => {
			this.#timer = null;
			this.load('refresh');
		}, 1000);
	}

	/** Loads earlier exchanges until the one at `at` is here; one page without it. */
	async reach(at: number | null) {
		for (let had = -1; this.more && this.exchanges.length > had;) {
			had = this.exchanges.length;
			await this.load('older', 50);
			if (at === null || (this.exchanges[0]?.at ?? 0) <= at) return;
		}
	}

	// eslint-disable-next-line svelte/prefer-svelte-reactivity
	#holds = new Set<Hold>();
	/**
	 * Keeps a view's place as earlier exchanges come in above it.
	 *
	 * @param keep - Called before they do: takes the place, and returns what
	 *   goes back to it once they are on the page.
	 * @returns Stops it.
	 */
	hold(keep: Hold): () => void {
		this.#holds.add(keep);
		return () => void this.#holds.delete(keep);
	}

	#older: Promise<void> | null = null;
	/** Loads a part of the chat; earlier parts one at a time, whoever asks. */
	async load(mode: Mode, size = PAGE): Promise<void> {
		if (mode !== 'older') return this.#load(mode, size);
		this.#older ??= this.#load(mode, size).finally(() => (this.#older = null));
		return this.#older;
	}

	async #load(mode: Mode, size: number): Promise<void> {
		const params =
			mode === 'older'
				? { before: this.exchanges[0]?.at, limit: size }
				: { limit: mode === 'refresh' ? 4 : PAGE };
		let page;
		this.loading = true;
		if (mode === 'older') this.stuck = false;
		try {
			page = await fetchSession(this.id, params);
		} catch (e) {
			if (mode === 'older') this.stuck = true;
			if (e instanceof Unauthorized) live.needToken = true;
			else if ((e as Error).message === 'no such session') this.missing = true;
			return;
		} finally {
			this.loading = false;
		}
		if (page.session) {
			this.session = page.session;
			// NOTE: an ended session from history stays out of the live lists
			if (page.session.activity !== 'gone' || live.sessions.has(page.session.id))
				live.put(page.session);
		}
		const conv = page.conversation;
		if (mode === 'older') {
			const back = [...this.#holds].map((keep) => keep());
			void tick().then(() => back.forEach((go) => go()));
			// NOTE: the chat may have been loaded anew meanwhile
			const had = this.exchanges;
			const older = conv.exchanges.filter((e) => !had.some((x) => x.id === e.id));
			this.exchanges = [...older, ...had];
			this.more = conv.more;
			this.textsGone = conv.texts_gone;
		} else if (mode === 'initial' || !conv.more || !this.exchanges.length) {
			this.exchanges = conv.exchanges;
			this.more = conv.more;
			this.textsGone = conv.texts_gone;
		} else {
			const cut = conv.exchanges[0].at;
			const kept = this.exchanges.filter((e) => e.at < cut);
			if (kept.length === this.exchanges.length && kept.length) return void this.load('initial');
			this.exchanges = [...kept, ...conv.exchanges];
		}
		if (page.stats) this.stats = page.stats;
		if (page.resources) this.resources = page.resources;
		if (page.messages) this.messages = page.messages;
		this.loaded = true;
		this.changed = { mode, n: this.changed.n + 1 };
	}

	/** Claude's last final reply, to leave only that one unfolded. */
	get lastReplyId(): number | null {
		for (let i = this.exchanges.length - 1; i >= 0; i--) {
			const reply = this.exchanges[i].items.findLast((it) => it.kind === 'reply');
			if (reply) return reply.id;
		}
		return null;
	}
}

export type Mode = 'initial' | 'refresh' | 'older';
/** Takes a place, and returns what goes back to it. */
export type Hold = () => () => void;

/** The last conversations looked at, so going back to one shows it at once. */
const KEEP = 8;
// eslint-disable-next-line svelte/prefer-svelte-reactivity
const kept = new Map<string, Convo>();

/**
 * The conversation of a session: the one kept from the last visit, read
 * again behind what it shows, or a new one.
 *
 * @param id - The session, as the address has it.
 * @returns It, and its content: done when there is something to show.
 */
export function openConvo(id: string): { convo: Convo; here: Promise<unknown> } {
	const had = kept.get(id);
	if (had?.loaded && !had.session?.private_chat) {
		kept.delete(id);
		kept.set(id, had);
		had.changed = { mode: 'initial', n: had.changed.n + 1 };
		void had.load('refresh');
		return { convo: had, here: Promise.resolve() };
	}
	const convo = new Convo(id);
	kept.set(id, convo);
	for (const old of [...kept.keys()].slice(0, -KEEP)) kept.delete(old);
	return { convo, here: convo.load('initial') };
}
