// The files Claude looked at or showed in one chat: their rows with the
// links to show them through, fetched when something on the page asks, and
// their order, for the lightbox to go through. A chat's page makes one
// (`provideMedia`), the pieces inside take it (`useMedia`).
//
// A picture's event reaches the hub a moment before the picture itself
// (the machine sends it on its own, `crates/collector/src/media.rs`), so
// one the hub does not have yet is asked for again while it is young.

import { getContext, setContext } from 'svelte';
import { Unauthorized } from './api/client';
import type { Attachment } from './api/types';
import { attachmentOf, refetch } from './attachments.svelte';
import { mediaOf, type Media } from './lightbox';
import { live } from './live/store.svelte';

/** A picture this young may still be on its way to the hub. */
const YOUNG_MS = 10 * 60_000;
/** The waits before each further question, in ms. */
const AGAIN_MS = [700, 1500, 3000, 6000, 12_000, 30_000, 60_000];

export class ChatMedia {
	/** By id; undefined: not known yet; null: the hub does not have it. */
	rows = $state<Record<string, Attachment | null | undefined>>({});
	/** The lightbox of the page; set by what has it. */
	viewer: (id: string, click?: MouseEvent) => void = () => {};
	/** Another list than the chat's for it to go through, while that is open. */
	list = $state.raw<(() => Media[]) | null>(null);
	#asked: Record<string, true> = {};
	#timers: Record<string, ReturnType<typeof setTimeout>> = {};

	/**
	 * Fetches a file's row, once.
	 *
	 * @param id - The attachment.
	 * @param at - When it was looked at or shown (ms).
	 */
	want(id: string, at: number) {
		if (this.#asked[id]) return;
		this.#asked[id] = true;
		this.#ask(id, Date.now() - at < YOUNG_MS ? 0 : AGAIN_MS.length, attachmentOf(id));
	}

	#ask(id: string, tries: number, answer: Promise<Attachment | null>) {
		answer
			.then((row) => {
				if (row || tries >= AGAIN_MS.length) this.rows[id] = row;
				else this.#later(id, tries);
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else if (tries < AGAIN_MS.length) this.#later(id, tries);
				else this.rows[id] = null;
			});
	}

	#later(id: string, tries: number) {
		this.#timers[id] = setTimeout(() => this.#ask(id, tries + 1, refetch(id)), AGAIN_MS[tries]);
	}

	/** A link that ran out: the row is fetched anew, once per call. */
	renew(id: string) {
		this.#ask(id, AGAIN_MS.length, refetch(id));
	}

	/**
	 * The pictures and videos among `ids` that can be shown, in that order.
	 *
	 * @param ids - The chat's files; one named twice counts once.
	 */
	among(ids: Iterable<string>): Media[] {
		const once = [...ids].filter((id, at, all) => all.indexOf(id) === at);
		return mediaOf(once.flatMap((id) => this.rows[id] ?? []));
	}

	/** Opens one of the chat's files over the page. */
	open(id: string, click?: MouseEvent) {
		this.list = null;
		this.viewer(id, click);
	}

	/**
	 * Opens a file over the page, with a list of its own to go through.
	 *
	 * @param list - What is before and after it, read anew as it changes.
	 */
	openIn(list: () => Media[], id: string, click?: MouseEvent) {
		this.list = list;
		this.viewer(id, click);
	}

	destroy() {
		for (const timer of Object.values(this.#timers)) clearTimeout(timer);
	}
}

const KEY = Symbol('chat-media');

export const provideMedia = () => setContext(KEY, new ChatMedia());
export const useMedia = () => getContext<ChatMedia>(KEY);
