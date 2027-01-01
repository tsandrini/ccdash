import type { Look } from '#lib/review.svelte.js';
import type { FileKind } from '#lib/review-tree.js';

/** What the tree says of a file. */
export type TreeFile = {
	path: string;
	kind: FileKind;
	/** What it is to you. */
	is: Look;
	/** Remarks on it. */
	said: number;
};
