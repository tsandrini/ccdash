// Ported from the author's own ACL module.
//
// How the permission catalogue is shaped for the picker and the lists:
// groups per resource, the tree a colon opens a level of, what a search
// finds, how a selection differs from what is saved, and what a box over
// several permissions shows and takes. Nothing here holds state or
// imports anything, so the tests read it too.
//
// A code is `resource:action` (`sessions:read`); one with more parts
// (`resource:part:action`) has everything between the first and the last
// as its sub-namespace. The catalogue's order is kept throughout: it is
// the hub's own (`crates/data/src/permissions.rs`), the one the
// documentation lists.

/** What the helpers need of a permission; the catalogue's entries are such. */
export type Coded = { code: string; description: string };

/** The permissions of a group that share what is between resource and action. */
export type PermissionSubGroup<P extends Coded> = {
	/** Null for the permissions directly under the resource. */
	subNamespace: string | null;
	permissions: P[];
};

/** A resource with every permission on it. */
export type PermissionGroup<P extends Coded> = {
	/** The first part of the codes (`sessions`). */
	namespace: string;
	subGroups: PermissionSubGroup<P>[];
	/** Every permission of the group, its sub-groups one after the other. */
	permissions: P[];
};

/**
 * The catalogue by resource, then by sub-namespace.
 *
 * @param permissions - The catalogue, in the order it is to be shown.
 * @returns A group per resource in the order each first appears; in a
 *   group the permissions directly under the resource first, then each
 *   sub-namespace in the order it first appears.
 *
 * @example
 * groupPermissions(PERMISSIONS)[0].namespace // 'sessions'
 */
export function groupPermissions<P extends Coded>(permissions: readonly P[]): PermissionGroup<P>[] {
	const groups = new Map<string, Map<string | null, P[]>>();
	for (const permission of permissions) {
		const parts = permission.code.split(':');
		const root = parts[0] || 'other';
		const sub = parts.length > 2 ? parts.slice(1, -1).join(':') : null;
		let subGroups = groups.get(root);
		if (!subGroups) groups.set(root, (subGroups = new Map()));
		let list = subGroups.get(sub);
		if (!list) subGroups.set(sub, (list = []));
		list.push(permission);
	}
	return [...groups.entries()].map(([namespace, subGroups]) => {
		const ordered = [...subGroups.entries()]
			// NOTE: a stable sort: only what is directly under the resource moves, to the front
			.sort(([a], [b]) => Number(a !== null) - Number(b !== null))
			.map(([subNamespace, list]) => ({ subNamespace, permissions: list }));
		return { namespace, subGroups: ordered, permissions: ordered.flatMap((s) => s.permissions) };
	});
}

/** A node of the tree: a resource, a part of a code, or a permission. */
export type PermissionTreeNode<P extends Coded> = {
	/** The code up to here (`sessions`, `sessions:read`). */
	path: string;
	/** Its last part. */
	segment: string;
	depth: number;
	/** The permission that ends exactly here: a leaf's. */
	permission: P | null;
	children: PermissionTreeNode<P>[];
	/** The code of every permission under it, its own included. */
	codes: P['code'][];
};

/**
 * The catalogue as a tree in which every colon opens a level.
 *
 * @param permissions - The catalogue, in the order it is to be shown.
 * @returns The resources, each with what is under it: branches before
 *   leaves, and otherwise in the order they first appear.
 *
 * @example
 * buildPermissionTree(PERMISSIONS)[0].children[0].path // 'sessions:read'
 */
export function buildPermissionTree<P extends Coded>(
	permissions: readonly P[]
): PermissionTreeNode<P>[] {
	const roots: PermissionTreeNode<P>[] = [];
	const byPath = new Map<string, PermissionTreeNode<P>>();

	for (const permission of permissions) {
		const parts = permission.code.split(':');
		let siblings = roots;
		let parentPath = '';
		parts.forEach((segment, depth) => {
			const path = parentPath ? `${parentPath}:${segment}` : segment;
			const leaf = depth === parts.length - 1;
			let node = byPath.get(path);
			if (!node) {
				node = { path, segment, depth, permission: null, children: [], codes: [] };
				byPath.set(path, node);
				siblings.push(node);
			}
			if (leaf && node.permission === null) node.permission = permission;
			node.codes.push(permission.code);
			siblings = node.children;
			parentPath = path;
		});
	}

	const sort = (nodes: PermissionTreeNode<P>[]): void => {
		// NOTE: a stable sort: only the branches move, to the front
		nodes.sort((a, b) => Number(a.children.length === 0) - Number(b.children.length === 0));
		for (const node of nodes) sort(node.children);
	};
	sort(roots);
	return roots;
}

/** Every node of a tree, a node before what is under it. */
export function* walkTree<P extends Coded>(
	nodes: readonly PermissionTreeNode<P>[]
): Generator<PermissionTreeNode<P>> {
	for (const node of nodes) {
		yield node;
		yield* walkTree(node.children);
	}
}

/** How many permissions a selection has more and fewer than what is saved. */
export type SelectionDiff = { added: number; removed: number };

/**
 * How a selection differs from what is saved, among some codes.
 *
 * @param codes - The codes asked about: a group's, a node's, all.
 * @param initial - What is saved.
 * @param current - What is picked now.
 * @returns How many of `codes` were added and removed; null when none was.
 *
 * @example
 * selectionDiff(['a', 'b', 'c'], new Set(['a', 'b']), new Set(['b', 'c'])) // { added: 1, removed: 1 }
 */
export function selectionDiff(
	codes: readonly string[],
	initial: ReadonlySet<string>,
	current: ReadonlySet<string>
): SelectionDiff | null {
	let added = 0;
	let removed = 0;
	for (const code of codes) {
		const was = initial.has(code);
		const is = current.has(code);
		if (is && !was) added++;
		if (was && !is) removed++;
	}
	return added || removed ? { added, removed } : null;
}

/**
 * The permissions a search finds.
 *
 * @param permissions - The catalogue.
 * @param has - Whether a text has what was searched for (`hasWords` over
 *   the folded text, `lib/match.ts`); it is asked about a permission's
 *   code and description together, so the words may be in either.
 * @returns The codes found.
 *
 * @example
 * matchPermissions(PERMISSIONS, (text) => text.includes('shells')) // Set { 'shells:read', 'shells:use' }
 */
export function matchPermissions<P extends Coded>(
	permissions: readonly P[],
	has: (text: string) => boolean
): Set<P['code']> {
	const found = new Set<P['code']>();
	for (const permission of permissions)
		if (has(`${permission.code} ${permission.description}`)) found.add(permission.code);
	return found;
}

/** The resource of a code (`sessions:read` is of `sessions`). */
export function namespaceOf(code: string): string {
	return code.split(':')[0] || 'other';
}

/** A code without its action (`sessions:read` is in `sessions`; a code of one part is itself). */
export function scopeOf(code: string): string {
	const parts = code.split(':');
	return parts.length > 1 ? parts.slice(0, -1).join(':') : code;
}

/**
 * Permissions by their scope, for a list that is only read.
 *
 * @param permissions - The permissions, in the order they are shown.
 * @returns A group per scope ({@link scopeOf}) in the order each first
 *   appears, its permissions in theirs.
 *
 * @example
 * groupByScope(PERMISSIONS)[0] // { scope: 'sessions', permissions: [the six on sessions] }
 */
export function groupByScope<P extends Coded>(
	permissions: readonly P[]
): { scope: string; permissions: P[] }[] {
	const groups = new Map<string, P[]>();
	for (const permission of permissions) {
		const scope = scopeOf(permission.code);
		const list = groups.get(scope);
		if (list) list.push(permission);
		else groups.set(scope, [permission]);
	}
	return [...groups].map(([scope, list]) => ({ scope, permissions: list }));
}

/**
 * A selection after some permissions were picked or dropped.
 *
 * @param order - Every permission there is, in the catalogue's order.
 * @param selected - What was picked before.
 * @param codes - Those that change.
 * @param on - Whether they are picked or dropped.
 * @returns What is picked now, in the catalogue's order whatever the
 *   order of the clicks; a code the catalogue does not list is not kept.
 *
 * @example
 * toggled(['a', 'b', 'c'], ['c'], ['a'], true) // ['a', 'c']
 */
export function toggled<C extends string>(
	order: readonly C[],
	selected: readonly C[],
	codes: readonly C[],
	on: boolean
): C[] {
	const next = new Set(selected);
	for (const code of codes) {
		if (on) next.add(code);
		else next.delete(code);
	}
	return order.filter((code) => next.has(code));
}

/** What a box over several permissions shows, and what a click on it takes. */
export type BoxState<C extends string> = {
	/** Every permission that can be picked is. */
	checked: boolean;
	/** Some are picked, and more could be. */
	indeterminate: boolean;
	/** How many are picked. */
	picked: number;
	/** The codes a click picks or drops: those that are open. */
	open: C[];
};

/**
 * The state of a box that stands for several permissions (a resource, a
 * group) when not all of them can be picked.
 *
 * @param codes - The permissions the box stands for.
 * @param selected - What is picked now.
 * @param locked - Whether a code cannot be picked, whatever it is now.
 * @returns The box is checked once nothing open is left to pick, so a
 *   click always changes something; a click takes the open codes only,
 *   and what is locked stays as it is.
 *
 * @example
 * boxState(['a', 'b', 'c'], new Set(['a']), (code) => code === 'c')
 * // { checked: false, indeterminate: true, picked: 1, open: ['a', 'b'] }
 */
export function boxState<C extends string>(
	codes: readonly C[],
	selected: ReadonlySet<string>,
	locked: (code: C) => boolean
): BoxState<C> {
	const open = codes.filter((code) => !locked(code));
	const picked = codes.reduce((n, code) => n + (selected.has(code) ? 1 : 0), 0);
	const left = open.some((code) => !selected.has(code));
	return {
		checked: picked > 0 && !left,
		indeterminate: picked > 0 && left,
		picked,
		open
	};
}
