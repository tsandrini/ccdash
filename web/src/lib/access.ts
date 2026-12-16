// What a token may do, worked out from the hub's answer to `GET /me`:
// the words for a missing permission, and the attributes that switch a
// control off with them. Nothing here holds state or touches the browser
// (that is `access.svelte.ts`), so the tests read it too.

import type { Me, Permission } from './api/types';

/** "This key" or "This device", as the hub names the caller in a refusal. */
export const whoIs = (me: Me | null): string => (me?.kind === 'key' ? 'This key' : 'This device');

/**
 * Why what needs `code` is off, in the hub's words for a refusal.
 *
 * @param me - What the hub last said the token is; null until it answered.
 * @param code - The permission the action's route needs.
 * @returns Nothing when the token holds the code. Until the hub has
 *   answered, everything is off.
 *
 * @example
 * whyNot(readOnlyKey, 'sessions:stop') // 'This key may not do this: missing sessions:stop'
 */
export function whyNot(me: Me | null, code: Permission): string | undefined {
	if (!me) return 'The hub has not said yet what this device may do';
	if (me.codes.includes(code)) return undefined;
	return `${whoIs(me)} may not do this: missing ${code}`;
}

/** What switches a control off, with why as its tooltip. */
export type Off = {
	disabled: true;
	title: string;
	'data-denied': '';
	'aria-label'?: string;
};

/**
 * The attributes of a control that is off for `why`: natively disabled
 * (no click reaches it), the reason as its tooltip, which a screen reader
 * says as its description, and `data-denied` for the stylesheet (it stays
 * hoverable, so the tooltip shows).
 *
 * @param why - The reason; undefined for a control that is on.
 * @param name - The control's own `title` where that is its only name (an
 *   icon): kept as its label, since the reason takes the tooltip.
 * @returns Nothing to spread for a control that is on.
 */
export function offFor(why: string | undefined, name?: string | null): Off | Record<string, never> {
	if (why === undefined) return {};
	return { disabled: true, title: why, 'data-denied': '', ...(name ? { 'aria-label': name } : {}) };
}
