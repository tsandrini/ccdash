// How a project stands, for a line or a tile of the Projects page.

import type { Project, Session } from '#lib/api/types.js';
import { entryParts } from '#lib/notes.js';
import { bare } from '#lib/now.js';
import { QUIET_MS, touchedAt } from '#lib/project-card.js';
import { keyOf } from '#lib/project-order.js';
import { active, type SideRow } from '#lib/side-list.js';
import { openRows } from '#lib/side-rows.js';

export type Standing = {
	key: string;
	ws: string;
	project: string | null;
	/** Its sessions that are at work or wait for you, and how many more are open. */
	going: SideRow[];
	resting: number;
	open: number;
	high: number;
	/** What was logged there last, else the note written last, in a line. */
	last: string;
	/** When it was last touched, by a session or a note; 0 for never. */
	touched: number;
	quiet: boolean;
};

/**
 * @param ws - Its workspace.
 * @param p - The project, or the workspace's own notes.
 * @param sessions - The sessions the hub follows.
 * @param now - The time it is.
 */
export function standingFor(ws: string, p: Project, sessions: Session[], now: number): Standing {
	const rows = openRows(
		sessions.filter(
			(s) => s.activity !== 'gone' && s.workspace === ws && (s.project ?? null) === p.project
		),
		() => false
	);
	const going = rows.filter(active);
	const [newest] = [p.issues, p.closed, p.docs, p.reports, p.memories]
		.flat()
		.sort((a, b) => b.updated_at - a.updated_at);
	const touched = Math.max(touchedAt(p), ...rows.map((r) => r.touched));
	return {
		key: keyOf(ws, p.project),
		ws,
		project: p.project,
		going,
		resting: rows.length - going.length,
		open: p.issues.length,
		high: p.issues.filter((i) => i.priority === 'high').length,
		last: p.latest ? entryParts(p.latest).head : bare(newest?.title ?? ''),
		touched,
		quiet: !rows.length && now - touched > QUIET_MS
	};
}
