// Which sessions worked in which worktree. A machine names a session only
// while its turn changed a file there: this remembers it past that turn.

import type { HostWorktrees } from './api/types.ts';

/** The sessions by `<host>:<path>`. */
export type Worked = Record<string, string[]>;

/** `before` with what the machines say now, without the worktrees that are
 * gone; the same object when nothing changed. */
export function workedNow(before: Worked, hosts: HostWorktrees[]): Worked {
	const now: Worked = {};
	for (const { host, worktrees } of hosts)
		for (const { path, sessions } of worktrees) {
			const key = `${host}:${path}`;
			const ids = [...new Set([...(before[key] ?? []), ...sessions])];
			if (ids.length) now[key] = ids;
		}
	return JSON.stringify(now) === JSON.stringify(before) ? before : now;
}
