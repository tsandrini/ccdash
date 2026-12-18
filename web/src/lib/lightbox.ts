// The lightbox (`components/app/Lightbox.svelte`): which files it shows,
// where one stands among them, what is loaded ahead, and which click and
// which move of a finger it takes. Nothing here holds state or imports
// anything, so the tests read it too.

import type { Attachment } from './api/types';

/** A picture or a video the lightbox shows. */
export type Media = {
	/** What tells it from the others of its list. */
	id: string;
	kind: 'image' | 'video';
	/** Where its bytes are. */
	url: string;
	/** Its name: the caption, the alternative text, the name it is downloaded as. */
	name: string;
	/** Its size in bytes, when known. */
	bytes?: number;
	/** When it was made or uploaded (ms), when known. */
	at?: number;
};

/** A finger has to travel this far sideways (CSS pixels) to move on. */
export const SWIPE_PX = 48;

/**
 * The pictures and videos among attachments, as the lightbox takes them.
 *
 * @param files - Attachments as the hub lists them.
 * @returns Those that are a picture or a video and have a link, in the
 *   order given.
 */
export function mediaOf(files: readonly Attachment[]): Media[] {
	return files.flatMap((a) =>
		(a.kind === 'image' || a.kind === 'video') && a.url
			? [{ id: a.id, kind: a.kind, url: a.url, name: a.name, bytes: a.bytes, at: a.created_at }]
			: []
	);
}

/**
 * The file to move to from `id`.
 *
 * @param items - The list, in the page's order.
 * @param id - The file that is open.
 * @param by - `-1` for the one before, `1` for the one after.
 * @returns Its neighbour's id, or null at either end (the list does not
 *   wrap around) and for a file the list does not have.
 */
export function step(
	items: readonly Pick<Media, 'id'>[],
	id: string | undefined,
	by: -1 | 1
): string | null {
	const at = items.findIndex((item) => item.id === id);
	return at < 0 ? null : (items[at + by]?.id ?? null);
}

/**
 * What is loaded while `id` is open, so that moving on shows at once.
 *
 * @param items - The list, in the page's order.
 * @param id - The file that is open.
 * @returns The open file and, of its two neighbours, the pictures: a
 *   video is loaded only once it is the one open.
 */
export function loaded<T extends Pick<Media, 'id' | 'kind'>>(
	items: readonly T[],
	id: string | undefined
): T[] {
	const at = items.findIndex((item) => item.id === id);
	if (at < 0) return [];
	return items.filter(
		(item, index) => index === at || (Math.abs(index - at) === 1 && item.kind === 'image')
	);
}

/**
 * Whether a click on a link is the lightbox's to take.
 *
 * @param event - The click.
 * @returns True for a plain click with the main button; with Ctrl, Cmd,
 *   Shift or Alt held, or already taken by something else, the link stays
 *   the browser's (a new tab, a new window, a download).
 */
export function plainClick(
	event: Pick<
		MouseEvent,
		'button' | 'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey' | 'defaultPrevented'
	>
): boolean {
	return (
		event.button === 0 &&
		!event.ctrlKey &&
		!event.metaKey &&
		!event.shiftKey &&
		!event.altKey &&
		!event.defaultPrevented
	);
}

/**
 * Which way a finger's move across the picture goes.
 *
 * @param dx - How far it went to the right (CSS pixels; negative: left).
 * @param dy - How far it went down.
 * @returns `1` (the next file) for a move to the left, `-1` for one to
 *   the right, `0` for one too short ({@link SWIPE_PX}) or more up or
 *   down than sideways.
 */
export function swipe(dx: number, dy: number): -1 | 0 | 1 {
	if (Math.abs(dx) < SWIPE_PX || Math.abs(dx) < 1.5 * Math.abs(dy)) return 0;
	return dx < 0 ? 1 : -1;
}
