// Files: the kinds the page offers and the files a kind and a search
// leave of what the hub keeps. Nothing here holds state or imports
// anything, so the tests read it too.

import type { Attachment, AttachmentKind } from './api/types';

/** The kinds the page offers, with their names; '' is every kind. */
export const KINDS: readonly (readonly [AttachmentKind | '', string])[] = [
	['', 'All'],
	['image', 'Pictures'],
	['audio', 'Sound'],
	['video', 'Video'],
	['file', 'Other']
];

/**
 * The kind an address asks for.
 *
 * @param value - What `kind=` says.
 * @returns That kind when the page offers it, every kind ('') otherwise:
 *   a link with a kind nobody knows shows the whole list, not an empty one.
 *
 * @example
 * kindOf('video') // 'video'
 * kindOf('archive') // ''
 */
export function kindOf(value: string): AttachmentKind | '' {
	return KINDS.find(([kind]) => kind === value)?.[0] ?? '';
}

/**
 * The files a kind and a search leave, in the order given.
 *
 * @param files - The files as the hub lists them.
 * @param kind - The kind to keep; '' keeps every kind.
 * @param search - A part of the name, capitals or not; white space
 *   around it is left out, and an empty one keeps every name.
 * @returns The files of that kind whose name has the search in it.
 *
 * @example
 * matching(files, 'image', 'cart') // the pictures with "cart" in their name
 */
export function matching<T extends Pick<Attachment, 'kind' | 'name'>>(
	files: readonly T[],
	kind: AttachmentKind | '',
	search: string
): T[] {
	const q = search.trim().toLowerCase();
	return files.filter(
		(a) => (!kind || a.kind === kind) && (!q || a.name.toLowerCase().includes(q))
	);
}
