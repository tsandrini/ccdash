// When a project, or what belongs to a whole workspace, was last touched.

import type { Project } from './api/types';

/** A project nobody touched for this long is a quiet one. */
export const QUIET_MS = 21 * 86_400_000;

/**
 * When a project was last touched: a note of it written, progress logged.
 * 0 when there is nothing in it.
 */
export const touchedAt = (p: Project): number =>
	Math.max(
		0,
		p.latest?.logged_at ?? 0,
		...[p.issues, p.closed, p.docs, p.reports, p.memories].flatMap((list) =>
			list.map((n) => n.updated_at)
		)
	);
