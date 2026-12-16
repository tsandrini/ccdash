// What the picker hands to each of its two views (`PermissionsTree`,
// `PermissionsGrouped`): the same selection, search and folding, so a
// change of view changes how it is drawn and nothing else.

import type { Permission } from '#lib/api/types.js';
import type { PermissionInfo } from '#lib/permissions.js';

/** The props of a view of the picker. */
export type ViewProps = {
	/** The whole catalogue, in the order it is shown. */
	permissions: readonly PermissionInfo[];
	/** What is picked now. */
	selected: ReadonlySet<Permission>;
	/** What is saved, for the `+N −M` marks; null for no marks. */
	initial: ReadonlySet<Permission> | null;
	/** The permissions the search found. */
	matches: ReadonlySet<Permission>;
	/** The search's words (`searchWords`); none while nothing is searched. */
	words: readonly string[];
	/** Nothing can be changed. */
	disabled: boolean;
	/**
	 * Why none of some permissions can be picked.
	 *
	 * @param codes - A permission's code, or those a box stands for.
	 * @returns The reason when any of them is closed to the caller, naming
	 *   those; nothing when all of them can be picked.
	 */
	why: (codes: readonly Permission[]) => string | undefined;
	/** Whether a resource (a branch, by its path) is unfolded. */
	isOpen: (path: string) => boolean;
	/** Folds or unfolds a resource. */
	onfold: (path: string) => void;
	/**
	 * Picks or drops permissions.
	 *
	 * @param codes - Those to change: of a box over several, the ones
	 *   that can be picked (`boxState`).
	 * @param on - Whether they are picked or dropped.
	 */
	ontoggle: (codes: readonly Permission[], on: boolean) => void;
};
