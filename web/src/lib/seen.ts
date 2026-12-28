// The pictures of a run of steps, and how large their thumbnails are.
// Nothing here holds state or imports anything, so the tests read it too.

import type { Item, SeenPicture } from './api/types';

/** A picture Claude looked at, and when. */
export type Seen = SeenPicture & { at: number };

/**
 * The pictures Claude looked at in a run of steps, in their order.
 *
 * @param items - The run.
 * @returns Each picture once, where it was first looked at.
 */
export function seenIn(items: readonly Item[]): Seen[] {
	const out: Seen[] = [];
	for (const item of items) {
		if (item.kind !== 'tool') continue;
		for (const p of item.pictures ?? [])
			if (!out.some((had) => had.id === p.id)) out.push({ ...p, at: item.at });
	}
	return out;
}

/**
 * Whether a call is one that showed a file and worked: the file's card
 * stands for it in the chat.
 *
 * @param item - An item of an exchange.
 */
export function isShowing(item: Item): boolean {
	return (
		item.kind === 'tool' &&
		item.ok &&
		(item.name === 'SendUserFile' || /^mcp__.*ccdash__file_show$/.test(item.name))
	);
}

/**
 * Whether a call proposed an instruction or a skill and a line of the chat
 * stands for it.
 *
 * @param item - An item of an exchange.
 * @param proposed - The names the exchange has a proposal's line of.
 */
export const isProposing = (item: Item, proposed: ReadonlySet<string>): boolean =>
	item.kind === 'tool' &&
	item.ok &&
	/^mcp__.*ccdash__harness_propose$/.test(item.name) &&
	proposed.has(item.summary);

/** The widest a thumbnail gets, times its height: a panorama is not a page wide. */
const WIDEST = 2.5;
/** The narrowest: a phone's screenshot, a long page. */
const NARROWEST = 0.45;

/**
 * A thumbnail's box: the picture's own proportions at `height`, within
 * bounds; a picture smaller than that keeps its size, down to what a
 * finger can hit.
 *
 * @param width - The picture's width (px), when known.
 * @param height - The picture's height.
 * @param tall - The height of a row of thumbnails.
 */
export function thumb(
	width: number | null | undefined,
	height: number | null | undefined,
	tall: number
): { width: number; height: number } {
	if (!width || !height) return { width: Math.round(tall * 1.5), height: tall };
	const ratio = Math.min(WIDEST, Math.max(NARROWEST, width / height));
	const high = Math.min(tall, Math.max(44, height));
	return { width: Math.max(44, Math.round(high * ratio)), height: high };
}
