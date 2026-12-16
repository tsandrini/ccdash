// A token's row in Settings › Devices: the status its badge shows, and
// why one of its actions is off for what the token is (a missing
// `devices:manage` is the control's own to say: `needs`). Nothing here
// holds state or imports anything, so the tests read it too.

import type { Permission, Token } from '../api/types';

const DAY_MS = 86_400_000;

/** A key's badge says when it ends from this many days before its end. */
export const ENDING_DAYS = 7;

/** What a token's badge says. */
export type TokenStatus =
	/** It is taken by the hub. */
	| { state: 'works' }
	/** A key in its last week: `left` is what remains of its life (ms). */
	| { state: 'ending'; left: number }
	/** A key past its expiry whose row the hub still keeps: renewed or revoked. */
	| { state: 'ended' }
	/** A device whose pairing link was not opened yet. */
	| { state: 'unopened' };

/**
 * The status of a token.
 *
 * @param token - The token as the hub lists it.
 * @param now - The time on this device (ms).
 * @returns `ended` only on the hub's word (`Token.ended`), never by this
 *   device's clock: what a row offers follows from it. That a key is in
 *   its last week is a matter of this device's clock.
 */
export function tokenStatus(
	token: Pick<Token, 'kind' | 'expires_at' | 'ended'>,
	now: number
): TokenStatus {
	if (token.ended) return { state: 'ended' };
	if (token.expires_at === null) return { state: 'works' };
	// NOTE: a device's expiry is its pairing link's hour, lifted by its first request
	if (token.kind === 'device') return { state: 'unopened' };
	const left = token.expires_at - now;
	return left <= ENDING_DAYS * DAY_MS ? { state: 'ending', left } : { state: 'works' };
}

/**
 * A status in the badge's words.
 *
 * @example
 * statusLabel({ state: 'ending', left: 3 * 86_400_000 }) // 'ends in 3 days'
 * statusLabel({ state: 'ending', left: 3_600_000 }) // 'ends within a day'
 */
export function statusLabel(status: TokenStatus): string {
	switch (status.state) {
		case 'works':
			return 'works';
		case 'ended':
			return 'ended';
		case 'unopened':
			return 'link not opened';
		case 'ending': {
			if (status.left < DAY_MS) return 'ends within a day';
			const days = Math.round(status.left / DAY_MS);
			return days === 1 ? 'ends in 1 day' : `ends in ${days} days`;
		}
	}
}

/** What a token's row lets be done to it. */
export type RowAction = 'rename' | 'grant' | 'renew' | 'revoke';

/** Who looks at the row. */
export type Onlooker = {
	/** "This key" or "This device" (`whoIs`). */
	who: string;
	/** What its token holds. */
	held: ReadonlySet<Permission>;
	/** The dev server signs its requests with a key of its own (`access.devKey`). */
	devKey: boolean;
};

/**
 * Why an action of a token's row is off, for what the token is.
 *
 * @param action - What the control does.
 * @param token - The row's token.
 * @param onlooker - The caller.
 * @returns Nothing when the hub would do it for a caller that may manage
 *   devices. Otherwise the reason, as the hub would refuse it: a token
 *   that holds more than the caller, or sees more workspaces than it, is
 *   out of its reach; an ended key is only renewed or revoked; only a key
 *   is renewed; and the dev server's key is not ended through the dev
 *   server.
 *
 * @example
 * whyOff('rename', endedKey, owner) // 'It has ended: renew it first'
 */
export function whyOff(
	action: RowAction,
	token: Pick<Token, 'kind' | 'codes' | 'current' | 'ended' | 'sees_more'>,
	onlooker: Onlooker
): string | undefined {
	if (token.codes.some((code) => !onlooker.held.has(code)))
		return `${onlooker.who} may not change a token that holds more than its own`;
	if (token.sees_more)
		return `${onlooker.who} may not change a token that sees more workspaces than its own`;
	if (action === 'renew' && token.kind !== 'key') return 'Only a key is renewed';
	if (token.ended && (action === 'rename' || action === 'grant'))
		return 'It has ended: renew it first';
	if (action === 'revoke' && token.current && onlooker.devKey)
		return "The dev server signs with this key: it is ended in the hub's own Devices settings";
	return undefined;
}
