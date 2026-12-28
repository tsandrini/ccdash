// Proposals as the panel words them: which drafts are ones, what a card
// calls them, and what became of one a chat holds a line of. Plain
// functions; the tests are beside.

import type { HarnessEntry, HarnessKind, HarnessVersion, HarnessView, Item } from './api/types';

/** A draft that waits, with its entry. */
export type Waiting = { entry: HarnessEntry; draft: HarnessVersion };

/** The line a session's chat has of a proposal. */
export type ProposalItem = Extract<Item, { kind: 'proposal' }>;

const NOUN: Record<HarnessKind, string> = { instruction: 'instruction', skill: 'skill' };

/**
 * The drafts of sessions and machines that wait, the longest first.
 *
 * @param entries - The hub's entries.
 */
export const waitingIn = (entries: readonly HarnessEntry[]): Waiting[] =>
	entries
		.flatMap((entry) => entry.drafts.map((draft) => ({ entry, draft })))
		.filter(({ draft }) => draft.origin.kind === 'session' || draft.origin.kind === 'machine')
		.sort((a, b) => a.draft.created_at - b.draft.created_at || a.entry.id - b.entry.id);

/** What a card is headed by. */
export function proposalTitle({ entry, draft }: Waiting): string {
	const noun = NOUN[entry.kind];
	if (draft.origin.kind === 'machine')
		return `The ${noun} was changed on ${draft.origin.detail || 'a machine'}`;
	if (entry.removed_at !== null) return `Claude proposes a removed ${noun} again`;
	return entry.published
		? `Claude proposes a change to the ${noun}`
		: `Claude proposes a new ${noun}`;
}

/** The longest note of a rejection, as the hub takes it (in bytes, since a
 * session is given so many of a message). */
export const NOTE_BYTES = 1_800;

/** How long a note is, as the hub counts. */
export const noteBytes = (note: string): number => new TextEncoder().encode(note).length;

/** What became of a proposal. */
export type Became = {
	state: 'waiting' | 'published' | 'rejected' | 'withdrawn' | 'replaced' | 'gone';
	/** The number it has now: a merge gives it another. Null once it is gone. */
	version: number | null;
	says: string;
	/** What Claude said it changes; empty once the proposal is gone. */
	why: string;
};

/**
 * What became of the proposal a chat has a line of.
 *
 * @param item - The line.
 * @param view - The entry; null for one that is not there or out of sight.
 */
export function becameOf(item: ProposalItem, view: HarnessView | null): Became {
	if (!view) return { state: 'gone', version: null, says: 'not there any more', why: '' };
	// NOTE: merged with what was published since, it has another number and is as old as it was
	const now =
		view.versions.find((v) => v.version === item.version) ??
		view.versions.find((v) => v.origin.kind === 'session' && v.created_at === item.at);
	// NOTE: a number goes for no other reason: a session has one draft waiting on an entry
	if (!now)
		return { state: 'replaced', version: null, says: 'replaced by its next proposal', why: '' };
	const { version, state, note: why } = now;
	switch (state) {
		case 'draft':
			return { state: 'waiting', version, says: 'waits for you', why };
		case 'published':
			return { state: 'published', version, says: `published as version ${version}`, why };
		case 'replaced':
			return {
				state: 'published',
				version,
				says: `published as version ${version}, and another one since`,
				why
			};
		case 'rejected':
			return { state: 'rejected', version, says: 'rejected', why };
		case 'withdrawn':
			return { state: 'withdrawn', version, says: 'withdrawn', why };
	}
}
