// Which project a session can be put under, and what is known of each.

import type { LaunchTarget } from './api/types';
import { basePath } from './format.ts';

/** A project as the dialog offers it. */
export type Offer = {
	name: string;
	/** The session's machine has a directory of it. */
	here: boolean;
};

/**
 * The projects of a workspace, by name: what every connected machine has.
 *
 * @param targets - The machines with their workspaces' projects.
 * @param workspace - The session's workspace.
 * @param host - The session's machine.
 */
export function offers(targets: LaunchTarget[], workspace: string, host: string): Offer[] {
	const out = new Map<string, Offer>();
	for (const t of targets)
		for (const w of t.workspaces)
			if (w.name === workspace)
				for (const name of w.projects)
					out.set(name, { name, here: t.host === host || (out.get(name)?.here ?? false) });
	return [...out.values()].sort((a, b) => a.name.localeCompare(b.name));
}

/**
 * The project a directory is of: the one it lies in under its workspace.
 *
 * @param targets - The machines with their workspaces' directories.
 * @param at - The session's machine, workspace and directory.
 * @returns Null for the workspace itself; undefined when it cannot be told.
 */
export function ofDirectory(
	targets: LaunchTarget[],
	at: { host: string; workspace: string; cwd: string }
): string | null | undefined {
	const root = targets
		.find((t) => t.host === at.host)
		?.workspaces.find((w) => w.name === at.workspace)
		?.dir?.replace(/\/+$/, '');
	const cwd = basePath(at.cwd).replace(/\/+$/, '');
	if (!root || (cwd !== root && !cwd.startsWith(`${root}/`))) return undefined;
	return cwd.slice(root.length + 1).split('/')[0] || null;
}
