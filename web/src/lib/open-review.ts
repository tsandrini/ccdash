// Shows the review of a worktree in the dock of a session's page, at a file.
import { pane } from './pane.svelte';
import { reviewOf } from './review.svelte';

/**
 * @param session - Whose page it is.
 * @param at - The worktree.
 * @param to - The file to go to; the review as it was left without one.
 */
export function openReview(
	session: string,
	at: { host: string; path: string },
	to?: { path: string; line: number | null }
) {
	reviewOf(at.host, at.path).jump = to ?? null;
	pane.show(session, 'changes', at.path);
}
