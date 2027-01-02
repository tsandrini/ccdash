// The order of the Projects page where a hand gave it: lists of projects,
// each by its key. Plain functions; the tests are beside.

/** A project, or a workspace's own row (`project` null), in one word. */
export const keyOf = (ws: string, project: string | null) => `${ws}/${project ?? ''}`;

/**
 * Puts what was placed by hand first, in that order, and the rest after it
 * as it comes.
 *
 * @param items - The items, in their order without a hand's.
 * @param key - What an item is called in `order`.
 * @param order - The keys placed by hand.
 */
export function placed<T>(items: T[], key: (item: T) => string, order: readonly string[]): T[] {
	const at = new Map(order.map((k, i) => [k, i]));
	const rank = (item: T) => at.get(key(item)) ?? order.length;
	return items
		.map((item, i) => ({ item, i }))
		.sort((a, b) => rank(a.item) - rank(b.item) || a.i - b.i)
		.map((x) => x.item);
}

/**
 * A list with a key put before another.
 *
 * @param keys - The list, with or without it.
 * @param key - What is put.
 * @param before - What it comes before; null is the end.
 */
export function put(keys: readonly string[], key: string, before: string | null): string[] {
	const rest = keys.filter((k) => k !== key);
	const at = before === null ? -1 : rest.indexOf(before);
	return at < 0 ? [...rest, key] : [...rest.slice(0, at), key, ...rest.slice(at)];
}

/** Whether a key names a project of the workspace. */
export const isIn = (ws: string, key: string) => key.startsWith(`${ws}/`);

/**
 * The order of all workspaces with one workspace's given anew.
 *
 * @param order - The keys placed by hand, of any workspace.
 * @param ws - The workspace.
 * @param keys - Its keys in their new order.
 */
export const rearranged = (order: readonly string[], ws: string, keys: readonly string[]) => [
	...order.filter((key) => !isIn(ws, key)),
	...keys
];
