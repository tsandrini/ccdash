// What a subagent's run (`AgentRun`: rounds of what it was told, did and
// came back with) says beyond its own fields.

import type { AgentRound, AgentRun, Subagent } from './api/types';

const ENTITIES: Record<string, string> = {
	amp: '&',
	lt: '<',
	gt: '>',
	quot: '"',
	'#39': "'"
};

/**
 * How a text starts, as one line without markup.
 *
 * @param html - The text as the hub rendered it.
 * @param max - Characters to keep.
 */
export function opening(html: string, max = 300): string {
	return html
		.replace(/<[^>]+>/g, ' ')
		.replace(/&(amp|lt|gt|quot|#39);/g, (_, name: string) => ENTITIES[name])
		.replace(/\s+/g, ' ')
		.trim()
		.slice(0, max);
}

/** What changes when a subagent did something: its run is read again then. */
export const stamp = (sub: Subagent | undefined): string =>
	sub ? [sub.started_at, sub.tools, sub.tool?.started_at, sub.ended_at].join('|') : '';

/** Whether a run lacks the end its session tells of: it was stopped, or
 * the store does not have it yet. */
export const unsettled = (run: AgentRun, sub: Subagent | undefined): boolean =>
	sub?.ended_at != null && run.rounds.at(-1)?.ended_at === null;

/** Tool calls of a run, also those that are not loaded. */
export const calls = (run: AgentRun): number =>
	run.rounds.reduce((n, r) => n + r.omitted + r.items.filter((i) => i.kind === 'tool').length, 0);

/**
 * How long a round took.
 *
 * @param run - The run.
 * @param i - Which of its rounds.
 * @param sub - The subagent while its session lists it.
 * @param now - The time now.
 * @returns Milliseconds up to its end: its answer, the next message, now
 *   while it works, or the last that is known of one that was stopped.
 */
export function took(run: AgentRun, i: number, sub: Subagent | undefined, now: number): number {
	const round = run.rounds[i];
	const next = run.rounds[i + 1];
	const end =
		round.ended_at ??
		next?.at ??
		(sub ? (sub.ended_at ?? now) : (round.items.at(-1)?.at ?? round.at));
	return Math.max(0, end - round.at);
}

/** How long it worked, over all rounds: what lies between two is not its. */
export const worked = (run: AgentRun, sub: Subagent | undefined, now: number): number =>
	run.rounds.reduce((ms, _, i) => ms + took(run, i, sub, now), 0);

/**
 * What stands at the end of a round.
 *
 * @param round - The round.
 * @param last - Whether none comes after it.
 * @param works - Whether the subagent works.
 * @returns `answer`: what it came back with; `silent`: it was done without
 *   a word; `stopped`: it never was done; `open`: it works on, or got the
 *   next message first.
 */
export function outcome(
	round: AgentRound,
	last: boolean,
	works: boolean
): 'answer' | 'silent' | 'stopped' | 'open' {
	if (round.ended_at !== null) return round.result_html ? 'answer' : 'silent';
	return last && !works ? 'stopped' : 'open';
}
