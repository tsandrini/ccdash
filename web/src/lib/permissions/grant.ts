// What a token is granted, as the dialogs of Settings › Devices edit it:
// a preset by its name or a set of its own, what a request says of it,
// and what a caller may hand out (only what it holds itself, as the hub
// enforces: `crates/hub/src/hub/http/devices.rs`, `mint` and
// `change_token`).
// Nothing here holds state or imports anything, so the tests read it too.

import type { Permission, Preset } from '../api/types';

/** The choice that is no preset: a set of its own. */
export const OWN_SET = 'own';

/** What a grant is chosen as: a preset by its name, or a set of its own. */
export type Choice = Preset | typeof OWN_SET;

/** A grant being edited: the choice, and the permissions it comes to. */
export type Grant = {
	choice: Choice;
	/** With a preset: what the preset holds now. With a set: what is picked. */
	codes: Permission[];
};

/** What a request says of a grant (`NewToken`, `TokenChange`). */
export type GrantBody = { preset: Preset } | { codes: Permission[] };

/** The presets as the catalogue lists them (`PRESETS`). */
type Presets = readonly { name: Preset; codes: readonly Permission[] }[];

/**
 * The grant a token holds.
 *
 * @param token - Its preset, or null with the permissions of its own set.
 * @returns The grant to start editing from: a copy, the token's own list
 *   is left alone.
 */
export function grantOf(token: { preset: Preset | null; codes: readonly Permission[] }): Grant {
	return { choice: token.preset ?? OWN_SET, codes: [...token.codes] };
}

/**
 * What a request says of a grant.
 *
 * @param grant - The grant as chosen.
 * @returns The preset's name when a preset is the choice, so the token
 *   follows the catalogue; the codes of a set of its own otherwise.
 *
 * @example
 * grantBody({ choice: 'read-only', codes: ['sessions:read'] }) // { preset: 'read-only' }
 * grantBody({ choice: 'own', codes: ['sessions:read'] }) // { codes: ['sessions:read'] }
 */
export function grantBody(grant: Grant): GrantBody {
	return grant.choice === OWN_SET ? { codes: [...grant.codes] } : { preset: grant.choice };
}

/**
 * The permissions a caller lacks of those it means to hand out.
 *
 * @param wanted - What is to be granted.
 * @param held - What the caller holds itself.
 * @returns Those of `wanted` the caller does not hold, in their order;
 *   none when it may grant all of them.
 */
export function lacking(
	wanted: readonly Permission[],
	held: ReadonlySet<Permission>
): Permission[] {
	return wanted.filter((code) => !held.has(code));
}

/**
 * Why a caller cannot grant something, in the hub's words for that
 * refusal.
 *
 * @param who - "This key" or "This device" (`whoIs`).
 * @param missing - What the caller lacks of it (`lacking`).
 * @param most - How many of them are named before the rest is counted:
 *   for a line on the page, where a tooltip names them all.
 * @returns Nothing when it lacks none.
 *
 * @example
 * whyNotGrant('This key', ['sessions:stop']) // 'This key may not grant this: missing sessions:stop'
 * whyNotGrant('This key', ['sessions:stop', 'notes:read', 'notes:write'], 1)
 * // 'This key may not grant this: missing sessions:stop and 2 more'
 */
export function whyNotGrant(
	who: string,
	missing: readonly Permission[],
	most = Infinity
): string | undefined {
	if (!missing.length) return undefined;
	// NOTE: "and 1 more" is no shorter than the code it stands for
	const named = missing.length - most > 1 ? missing.slice(0, most) : missing;
	const rest = missing.length - named.length;
	return `${who} may not grant this: missing ${named.join(', ')}${rest ? ` and ${rest} more` : ''}`;
}

/**
 * The grant a new token's dialog opens with.
 *
 * @param preset - The preset that is the default for the token's kind.
 * @param presets - The catalogue's presets.
 * @param held - What the caller holds itself.
 * @returns The preset when the caller holds all of it; otherwise a set of
 *   its own with what the caller holds of the preset, since it cannot
 *   hand out the preset itself.
 */
export function startingGrant(
	preset: Preset,
	presets: Presets,
	held: ReadonlySet<Permission>
): Grant {
	const codes = presets.find((p) => p.name === preset)?.codes ?? [];
	const open = codes.filter((code) => held.has(code));
	return open.length === codes.length
		? { choice: preset, codes: [...codes] }
		: { choice: OWN_SET, codes: open };
}

/**
 * Whether two grants are the same grant.
 *
 * @returns True for the same preset, and for two sets of the same
 *   permissions in any order. A preset and a set are never the same,
 *   even with the same permissions today: the preset follows the
 *   catalogue, the set stays as picked.
 */
export function sameGrant(a: Grant, b: Grant): boolean {
	if (a.choice !== b.choice) return false;
	if (a.choice !== OWN_SET) return true;
	const codes = new Set(a.codes);
	return codes.size === new Set(b.codes).size && b.codes.every((code) => codes.has(code));
}

/**
 * What a change of grant takes away.
 *
 * @param before - What the token holds.
 * @param after - What it is to hold.
 * @returns The permissions of `before` that `after` lacks, in their order.
 */
export function taken(before: readonly Permission[], after: readonly Permission[]): Permission[] {
	const kept = new Set(after);
	return before.filter((code) => !kept.has(code));
}

/**
 * Why a grant cannot be asked of the hub as it stands.
 *
 * @returns Nothing for a preset and for a set with a permission in it;
 *   the hub refuses an empty set.
 */
export function grantProblem(grant: Grant): string | undefined {
	return grant.choice === OWN_SET && grant.codes.length === 0
		? 'Pick at least one permission'
		: undefined;
}
