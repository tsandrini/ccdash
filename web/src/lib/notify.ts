// The notification kinds a device can mute (Settings › This device), with
// their labels; the names are the hub's `Category`.

import type { Category } from './api/types';

export const CATEGORIES: { id: Category; label: string; group: 'sessions' | 'workspace' }[] = [
	{ id: 'permission', label: 'Permission prompts', group: 'sessions' },
	{ id: 'question', label: 'Questions', group: 'sessions' },
	{ id: 'plan', label: 'Plans to approve', group: 'sessions' },
	{ id: 'turn', label: 'Finished turns', group: 'sessions' },
	{ id: 'ws_held', label: 'Held snapshots', group: 'workspace' },
	{ id: 'ws_conflict', label: 'Conflicts', group: 'workspace' },
	{ id: 'ws_new', label: 'New directories over the threshold', group: 'workspace' },
	{ id: 'ws_failing', label: 'Units failing for a while', group: 'workspace' }
];

/** Whether a subscription (null categories = all) wants a kind. */
export const wants = (categories: string[] | null | undefined, id: Category) =>
	categories == null || categories.includes(id);

/** What a browser says of itself, for the guess of where its device stands. */
export type Browser = {
	userAgent: string;
	/** `navigator.userAgentData.mobile`, where the browser has it. */
	mobile?: boolean;
	/** `navigator.maxTouchPoints`. */
	touchPoints: number;
};

/**
 * Whether a browser runs on a computer at a desk and not on a phone or a
 * tablet: the first answer to "A device at the desk" when push is turned
 * on, which the owner can change.
 *
 * @param browser - what the browser says of itself
 * @returns false for a phone or a tablet, true for everything else
 *
 * @example
 * atDesk({ userAgent: navigator.userAgent, touchPoints: navigator.maxTouchPoints })
 */
export function atDesk(browser: Browser): boolean {
	if (browser.mobile) return false;
	if (/Android|iPhone|iPad|iPod|Mobile|Tablet/i.test(browser.userAgent)) return false;
	// NOTE: iPadOS says it is a Mac; no Mac has a touch screen
	return !(/Macintosh/.test(browser.userAgent) && browser.touchPoints > 1);
}
