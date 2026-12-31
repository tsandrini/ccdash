// The composer's drafts: kept on the hub (`live.drafts`, `putDraft`) so a
// prompt begun on the phone is on the desktop, and in localStorage as the
// copy for a reload before the hub answers. A field writes through
// `noteDraft` on every change (the hub after a short pause), and adopts
// what the hub says through `remoteDraft` when it did not type meanwhile;
// a draft sent or emptied elsewhere goes from here too (`draft-sync.ts`).
// A token that may not reply (`sessions:reply`) keeps its text on the
// device alone: nothing of it is sent. So does a token held to some
// workspaces with the start sheet's drafts, which stand in no workspace
// (the hub has none of them for it: 404).

import { access } from './access.svelte';
import { background, Unauthorized } from './api/client';
import { putDraft } from './api/index';
import { Drafts } from './draft-sync';
import { live } from './live/store.svelte';
import { prefs } from './prefs.svelte';

/** How long after the last keystroke the hub gets the draft. */
export const DRAFT_DEBOUNCE_MS = 800;

/** The draft key of a session's composer. */
export const sessionDraft = (id: string) => `session:${id}`;

/** Whether a draft is a session's (its composer's, or the prompt it is
 * resumed with), as against the start sheet's, which is no session's. */
export const ofSession = (key: string) => /^(session|resume):/.test(key);

/** Whether this token keeps the draft `key` on the hub; else the text
 * stays on this device. */
export const onHub = (key: string) =>
	access.can('sessions:reply') && (ofSession(key) || !access.limited);

/** The machine "Edit in the editor" opens it on: the one Settings names,
 * else the machine this device sits on (`live.here`), else `preferred`
 * (the session's host, the start sheet's), else the first connected one
 * whose collector opens an editor; null when none can. */
export function editHostFor(preferred?: string | null): string | null {
	const can = (name: string | null | undefined) =>
		Boolean(name) && live.hosts.some((h) => h.name === name && h.connected && h.features.edit);
	if (can(prefs.editHost)) return prefs.editHost;
	if (can(live.here)) return live.here;
	if (can(preferred)) return preferred ?? null;
	return live.hosts.find((h) => h.connected && h.features.edit)?.name ?? null;
}

const drafts = new Drafts(
	{
		ready: () => live.ready && live.conn.kind === 'live',
		onHub,
		told: (key) => live.drafts.get(key),
		read: (key) => prefs.draft(key),
		keep: (key, kept) => prefs.setDraft(key, kept),
		async put(key, text) {
			try {
				const { draft } = await background(() => putDraft(key, text));
				live.putDraft(draft);
				return draft.text;
			} catch (e) {
				if (e instanceof Unauthorized) live.needToken = true;
				throw e;
			}
		}
	},
	DRAFT_DEBOUNCE_MS
);

/** The text a field starts with: the hub's, unless more was typed here
 * since; this device's copy until the hub is heard. */
export const initialDraft = (key: string): string => drafts.open(key);

/** The field's text changed: kept here at once, sent to the hub after a
 * pause (an empty text drops the draft). */
export const noteDraft = (key: string, text: string) => drafts.note(key, text);

/** Sends what waits for the hub now (before a send, an edit, leaving). */
export const flushDraft = (key: string): Promise<void> => drafts.flush(key);

/** A draft was sent as a prompt: nothing is left of it anywhere. */
export const clearDraft = (key: string) => drafts.clear(key);

/** What the hub says of the draft now (read in an effect: it follows): the
 * text to take, empty when the draft was sent or emptied on another
 * device; null when the field keeps its own. */
export const remoteDraft = (key: string): string | null => drafts.heard(key);

/** The field and the hub have the same text, after a send through another
 * path (the edit request carries the text itself). */
export const markSynced = (key: string, text: string) => drafts.agreed(key, text);
