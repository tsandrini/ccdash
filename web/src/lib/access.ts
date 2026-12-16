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

/**
 * Why a token held to some workspaces is kept from what belongs to the
 * hub as a whole, in the hub's words for that refusal (a 403 that names
 * no permission: none is missing).
 *
 * @param me - What the hub last said the token is; null until it answered.
 * @param what - What it would do, as the sentence goes on after "may not".
 * @returns Nothing for a token that sees every workspace, and until the
 *   hub has answered (`whyNot` says that).
 *
 * @example
 * whyHeld(acmeKey, 'change a setting that lists workspaces')
 * // 'This key may not change a setting that lists workspaces: it sees only some workspaces'
 */
export function whyHeld(me: Me | null, what: string): string | undefined {
	if (!me || me.workspaces === null) return undefined;
	return `${whoIs(me)} may not ${what}: it sees only some workspaces`;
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

/** What switches a control off for what it acts on, with why as its tooltip. */
export type Unfit = { disabled: true; title: string; 'data-off': '' };

/**
 * The attributes of a control that is off for what it acts on, whatever
 * the token holds: a key that has ended is not renamed. As {@link offFor},
 * under a mark of its own (`data-off`, hoverable the same way), so that
 * `data-denied` stays what a missing permission switched off: the sweep
 * counts those (`scripts/viewports.mjs`).
 *
 * @param why - The reason; undefined for a control that is on.
 * @returns Nothing to spread for a control that is on.
 *
 * @example
 * <Button needs="devices:manage" {...offBecause(ended ? 'It has ended: renew it first' : undefined)}>
 */
export function offBecause(why: string | undefined): Unfit | Record<string, never> {
	return why === undefined ? {} : { disabled: true, title: why, 'data-off': '' };
}
