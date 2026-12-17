// Which workspaces a token sees, as the dialogs of Settings › Devices
// edit it: all of them or a list by name, what a request says of it, what
// a caller may hand out (only what it sees itself, as the hub enforces:
// `crates/hub/src/hub/http/devices.rs`, `limit_of`), a row's words for it,
// and the one line that says a limit is no wall for a permission that
// reaches further. Nothing here holds state or imports anything, so the
// tests read it too.

import type { Hint, Permission } from '../api/types';

/** The workspaces a token is held to, by name; null: it sees all of them. */
export type Limit = string[] | null;

/** What a request says of a limit (`NewToken`, `TokenChange`). */
export type LimitBody = { workspaces: string[] | null };

/**
 * The limit a token has.
 *
 * @param token - Its workspaces as the hub lists them.
 * @returns The limit to start editing from: a copy, the token's own list
 *   is left alone.
 */
export function limitOf(token: { workspaces: readonly string[] | null }): Limit {
	return token.workspaces === null ? null : [...token.workspaces];
}

/**
 * What a request for a new token says of its limit: always in words, so
 * that the hub refuses what the caller may not hand out instead of making
 * something else.
 *
 * @example
 * limitBody(null) // { workspaces: null }
 * limitBody(['acme']) // { workspaces: ['acme'] }
 */
export function limitBody(limit: Limit): LimitBody {
	return { workspaces: limit === null ? null : [...limit] };
}

/**
 * Whether two limits are the same limit.
 *
 * @returns True for two that see all, and for two lists of the same
 *   names in any order. "All" and a list of every workspace there is now
 *   are not the same: a workspace added later is seen by the first alone.
 */
export function sameLimit(a: Limit, b: Limit): boolean {
	if (a === null || b === null) return a === b;
	const names = new Set(a);
	return names.size === new Set(b).size && b.every((name) => names.has(name));
}

/**
 * What a change of a token says of its limit.
 *
 * @param saved - The limit the token has.
 * @param limit - The limit it is to have.
 * @returns Nothing to say when it stays as it is (left out, the hub keeps
 *   it); the new limit otherwise, null to lift it.
 */
export function limitChange(saved: Limit, limit: Limit): LimitBody | Record<string, never> {
	return sameLimit(saved, limit) ? {} : limitBody(limit);
}

/**
 * Why a limit cannot be asked of the hub as it stands.
 *
 * @returns Nothing for all workspaces and for a list with a name in it;
 *   the hub refuses an empty list.
 */
export function limitProblem(limit: Limit): string | undefined {
	return limit !== null && limit.length === 0 ? 'Pick at least one workspace' : undefined;
}

/**
 * Names as a sentence says them.
 *
 * @example
 * listed(['acme']) // 'acme'
 * listed(['acme', 'personal', 'lab']) // 'acme, personal and lab'
 */
export function listed(names: readonly string[]): string {
	if (names.length < 2) return names.join('');
	return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

/** A workspace a token can be held to, as the field offers it. */
export type Offered = {
	name: string;
	/** The hub shows the caller no workspace of that name (it is gone, or
	 * renamed): the token sees nothing through it. */
	gone: boolean;
};

/**
 * The workspaces the field offers to tick.
 *
 * @param known - The hub's workspaces as the caller sees them, in the
 *   hub's order.
 * @param saved - The limit the token has; null for a new token and for
 *   one that sees all.
 * @returns The hub's, then the names the token is held to that the hub
 *   does not show: they stay to be seen and unticked.
 */
export function offered(known: readonly string[], saved: Limit): Offered[] {
	const stale = (saved ?? []).filter((name) => !known.includes(name));
	return [
		...known.map((name) => ({ name, gone: false })),
		...stale.map((name) => ({ name, gone: true }))
	];
}

/**
 * A limit after one of its boxes was clicked.
 *
 * @param limit - The names ticked.
 * @param name - The workspace clicked.
 * @param on - Whether its box is ticked now.
 * @param order - The order the field shows them in, which the list keeps.
 * @returns The names ticked after it.
 */
export function ticked(
	limit: readonly string[],
	name: string,
	on: boolean,
	order: readonly string[]
): string[] {
	const names = new Set(limit);
	if (on) names.add(name);
	else names.delete(name);
	const rank = (n: string) => {
		const at = order.indexOf(n);
		return at < 0 ? order.length : at;
	};
	return [...names].sort((a, b) => rank(a) - rank(b));
}

/**
 * Why a caller cannot hand out every workspace, as the hub would refuse
 * it: a token hands out only what it sees itself.
 *
 * @param who - "This key" or "This device" (`whoIs`).
 * @param own - The caller's own limit (`Me.workspaces`).
 * @returns Nothing for a caller that sees all.
 *
 * @example
 * whyNotAll('This key', ['acme']) // 'This key sees only acme and hands out no more'
 */
export function whyNotAll(who: string, own: Limit): string | undefined {
	if (own === null) return undefined;
	return own.length
		? `${who} sees only ${listed(own)} and hands out no more`
		: `${who} sees no workspace and hands out none`;
}

/**
 * The limit a new token's dialog opens with: its maker's own, which is
 * also what the hub gives a token whose request names none.
 *
 * @param own - The caller's own limit (`Me.workspaces`); undefined until
 *   the hub has said.
 */
export function startingLimit(own: Limit | undefined): Limit {
	return own ? [...own] : null;
}

/**
 * What a token's row says of what it sees.
 *
 * @param token - Its workspaces as the hub lists them for this caller:
 *   of a token that sees more than the caller, only the caller's own
 *   names (`sees_more`).
 * @param who - "This key" or "This device" (`whoIs`): the caller.
 * @param most - How many names are said before they are counted.
 * @returns Nothing for a token that sees every workspace and no more than
 *   the caller: a row says a limit, not its absence.
 *
 * @example
 * seesLabel({ workspaces: ['acme'], sees_more: false }, 'This key') // 'sees only acme'
 * seesLabel({ workspaces: null, sees_more: true }, 'This key') // 'sees more than this key'
 */
export function seesLabel(
	token: { workspaces: readonly string[] | null; sees_more: boolean },
	who: string,
	most = 2
): string | null {
	if (token.sees_more) return `sees more than ${who.toLowerCase()}`;
	const names = token.workspaces;
	if (names === null) return null;
	if (names.length === 0) return 'sees no workspace';
	return names.length > most
		? `sees only ${names.length} workspaces`
		: `sees only ${listed(names)}`;
}

/** The same in full, for a tooltip: every name. */
export function seesTitle(
	token: { workspaces: readonly string[] | null; sees_more: boolean },
	who: string
): string {
	const names = token.workspaces ?? [];
	if (token.sees_more) {
		return names.length
			? `It sees ${listed(names)} and workspaces ${who.toLowerCase()} does not see`
			: `It sees workspaces ${who.toLowerCase()} does not see`;
	}
	if (token.workspaces === null) return 'It sees every workspace';
	return names.length
		? `It sees only ${listed(names)}: nothing of another workspace, and nothing that stands in none`
		: 'It is held to workspaces the hub no longer has: it sees nothing';
}

/** A permission as the catalogue lists it (`PERMISSIONS`). */
type Listed = { code: Permission; description: string; hint: Hint | null };

/**
 * The permissions of a grant that reach beyond the workspaces a token
 * sees: those the catalogue marks "more" (`escalation`).
 *
 * @param codes - What the token holds.
 * @param catalogue - The catalogue, in its order.
 */
export function reaching(codes: readonly Permission[], catalogue: readonly Listed[]): Listed[] {
	const held = new Set(codes);
	return catalogue.filter((p) => p.hint === 'escalation' && held.has(p.code));
}

/**
 * The line that says a limit is no wall: a token held to some workspaces
 * that may make code run reaches whatever is on the machine.
 *
 * @param limit - The workspaces the token is held to.
 * @param codes - What the token holds.
 * @param catalogue - The catalogue, in its order.
 * @returns Nothing for a token that sees all, and for one that holds no
 *   permission marked "more". Otherwise one sentence: the first such
 *   permission in the catalogue's words, the others counted.
 *
 * @example
 * reachWarning(['acme'], ['sessions:launch'], PERMISSIONS)
 * // 'Sees only acme, but may start sessions on a machine: that reaches beyond it.'
 */
export function reachWarning(
	limit: Limit,
	codes: readonly Permission[],
	catalogue: readonly Listed[]
): string | undefined {
	if (limit === null || limit.length === 0) return undefined;
	const [first, ...rest] = reaching(codes, catalogue);
	if (!first) return undefined;
	const does = first.description.charAt(0).toLowerCase() + first.description.slice(1);
	const more = rest.length
		? ` (and what ${rest.length} more ${rest.length === 1 ? 'permission' : 'permissions'} marked "more" allow)`
		: '';
	const beyond = limit.length === 1 ? 'it' : 'them';
	return `Sees only ${listed(limit)}, but may ${does}${more}: that reaches beyond ${beyond}.`;
}
