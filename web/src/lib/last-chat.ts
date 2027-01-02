// The chat looked at last: what "Sessions" leads to. This tab's own; a new
// tab starts with the one any tab had.

import { browser } from '$app/env';

const KEY = 'ccdash.last-chat';

/** A session with what the scope narrows by. */
export type LastChat = { id: string; workspace: string | null; host: string };

/** The chat looked at last; null before the first, or when it was let go. */
export function lastChat(): LastChat | null {
	if (!browser) return null;
	try {
		const raw = JSON.parse(sessionStorage.getItem(KEY) ?? localStorage.getItem(KEY) ?? 'null');
		return typeof raw?.id === 'string' && typeof raw.host === 'string'
			? { id: raw.id, workspace: raw.workspace ?? null, host: raw.host }
			: null;
	} catch {
		return null;
	}
}

/** Keeps which chat is looked at; null lets go of one that is no longer there. */
export function keepChat(chat: LastChat | null) {
	try {
		for (const store of [sessionStorage, localStorage])
			if (chat) store.setItem(KEY, JSON.stringify(chat));
			else store.removeItem(KEY);
	} catch {
		// a full store: the newest chat is opened instead
	}
}
