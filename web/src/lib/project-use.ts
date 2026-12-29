// What the rows of the figures by project are called.

import type { ProjectUse } from './api/types.ts';
import { place } from './format.ts';

export type NamedUse = ProjectUse & { label: string };

/**
 * The figures by project, each under its name: the project's, the
 * workspace's for what ran in the workspace itself, the directory's outside
 * every workspace. Where two would read the same, each says which one it is:
 * by its workspace, outside of any by the whole path.
 *
 * @param uses the figures as the hub sends them, their order kept
 * @param wsName what the workspace with an identifier is called
 */
export function namedUses(uses: ProjectUse[], wsName: (id: string) => string): NamedUse[] {
	const short = (use: ProjectUse) =>
		use.project ??
		(use.workspace !== null
			? wsName(use.workspace)
			: use.cwd !== null
				? place(use.cwd)
				: 'Sessions no longer kept');
	const long = (use: ProjectUse) =>
		use.workspace !== null
			? use.project !== null
				? `${use.project} (${wsName(use.workspace)})`
				: `${wsName(use.workspace)} (the workspace)`
			: (use.cwd ?? short(use));
	const times = new Map<string, number>();
	for (const use of uses) times.set(short(use), (times.get(short(use)) ?? 0) + 1);
	return uses.map((use) => ({
		...use,
		label: times.get(short(use)) === 1 ? short(use) : long(use)
	}));
}
