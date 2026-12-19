// The orders the Sessions page offers. Each ends in the same keys (the
// start, the id, the machine), so sessions with equal times keep their
// places whatever order the hub sent them in.

import type { Session } from './api/types';

/** The orders the Sessions page offers for the sessions of a group. */
export const SESSION_SORTS = [
	['latest', 'Latest activity'],
	['longest', 'Longest in its state'],
	['newest', 'Newest'],
	['oldest', 'Oldest'],
	['name', 'Name'],
	['machine', 'Machine']
] as const;
export type SessionSort = (typeof SESSION_SORTS)[number][0];

export type Order = (a: Session, b: Session) => number;

// NOTE: not `localeCompare`: the same on every device
const plain = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
const same: Order = (a, b) => plain(a.id, b.id) || plain(a.host, b.host);

/** The session started first comes first; never 0 for two sessions. */
export const older: Order = (a, b) => a.started_at - b.started_at || same(a, b);
/** The session started last comes first; never 0 for two sessions. */
export const newer: Order = (a, b) => b.started_at - a.started_at || same(a, b);

/**
 * The comparator of each order.
 *
 * @param name - What a session is called in the list, for the orders by name.
 * @returns Per order its comparator; equal keys fall to the start time in
 *   the order's own direction, then to the id and the machine.
 */
export function orders(name: (s: Session) => string): Record<SessionSort, Order> {
	const byName: Order = (a, b) => name(a).localeCompare(name(b));
	return {
		latest: (a, b) => b.last_event_at - a.last_event_at || newer(a, b),
		longest: (a, b) => a.activity_since - b.activity_since || older(a, b),
		newest: newer,
		oldest: older,
		name: (a, b) => byName(a, b) || older(a, b),
		machine: (a, b) => a.host.localeCompare(b.host) || byName(a, b) || older(a, b)
	};
}
