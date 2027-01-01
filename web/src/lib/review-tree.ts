// The changed files as a tree of directories, in the order a file manager
// has them: directories first, each by its name. Plain functions, no DOM.

/** What became of a file. */
export type FileKind = 'new' | 'changed' | 'deleted';

/** @param status - As the API has it: `modified`, `added`, `deleted`, `new`. */
export const kindOf = (status: string): FileKind =>
	status === 'new' || status === 'added' ? 'new' : status === 'deleted' ? 'deleted' : 'changed';

/** A line of the tree. */
export type TreeRow<T> = {
	/** The file's path, or the directory's, without a slash at its end. */
	path: string;
	/** What the line says: a directory that holds only another one is one line with it. */
	name: string;
	depth: number;
} & ({ dir: true; items: T[] } | { dir: false; item: T });

type Dir<T> = { dirs: Map<string, Dir<T>>; files: { name: string; item: T }[] };
const order = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/**
 * Every line of the tree, with nothing folded.
 *
 * @param items - The files, in any order.
 * @example
 * treeOf([{ path: 'web/src/a.ts' }, { path: 'web/src/b.ts' }, { path: 'x' }])
 * // web/src · a.ts · b.ts · x
 */
export function treeOf<T extends { path: string }>(items: T[]): TreeRow<T>[] {
	const root: Dir<T> = { dirs: new Map(), files: [] };
	for (const item of items) {
		const parts = item.path.split('/');
		const name = parts.pop()!;
		let at = root;
		for (const part of parts) {
			let next = at.dirs.get(part);
			if (!next) at.dirs.set(part, (next = { dirs: new Map(), files: [] }));
			at = next;
		}
		at.files.push({ name, item });
	}
	const out: TreeRow<T>[] = [];
	const walk = (dir: Dir<T>, above: string, depth: number): T[] => {
		const held: T[] = [];
		const dirs = [...dir.dirs].sort(([a], [b]) => order.compare(a, b));
		for (let [name, sub] of dirs) {
			while (!sub.files.length && sub.dirs.size === 1) {
				const [[only, inner]] = sub.dirs;
				name = `${name}/${only}`;
				sub = inner;
			}
			const path = above + name;
			const row: TreeRow<T> = { dir: true, path, name, depth, items: [] };
			out.push(row);
			row.items = walk(sub, `${path}/`, depth + 1);
			held.push(...row.items);
		}
		for (const { name, item } of dir.files.sort((a, b) => order.compare(a.name, b.name))) {
			out.push({ dir: false, path: item.path, name, depth, item });
			held.push(item);
		}
		return held;
	};
	walk(root, '', 0);
	return out;
}

/** The lines that show while some directories are folded. */
export function unfolded<T>(rows: TreeRow<T>[], folded: (path: string) => boolean): TreeRow<T>[] {
	let under: string | null = null;
	return rows.filter((r) => {
		if (under !== null && r.path.startsWith(under)) return false;
		under = r.dir && folded(r.path) ? `${r.path}/` : null;
		return true;
	});
}

/** The files in the order the tree has them. */
export const inTreeOrder = <T extends { path: string }>(items: T[]): T[] =>
	treeOf(items).flatMap((r) => (r.dir ? [] : [r.item]));

/**
 * Whether a path has what was typed: every word of it, anywhere.
 *
 * @example
 * pathHas('web/src/lib/dock.svelte.ts', 'lib dock') // true
 */
export const pathHas = (path: string, typed: string): boolean => {
	const low = path.toLowerCase();
	return typed
		.toLowerCase()
		.split(/\s+/)
		.every((word) => low.includes(word));
};

/** A file a program writes: a lock, something minified, a snapshot. */
export const isGenerated = (path: string): boolean =>
	/(^|\/)(package-lock\.json|npm-shrinkwrap\.json|pnpm-lock\.yaml|go\.sum|[\w.-]+\.lock|bun\.lockb?)$|\.min\.(js|css)$|\.(snap|map)$/i.test(
		path
	);
