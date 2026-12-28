// How the chat groups the items of an exchange: runs of steps as one block,
// the subagents that finished meanwhile as one, a worktree made or removed
// as a card, and everything else by itself.

import type { Item } from './api/types';
import { isProposing, isShowing } from './seen.ts';

export type Part<E> =
	| { kind: 'steps'; key: string; items: Item[]; omitted: number }
	| { kind: 'agents'; key: string; items: Item[] }
	| { kind: 'worktree'; key: string; item: Item; event: E }
	| { kind: 'item'; key: string; item: Item };

const STEPS = new Set(['tool', 'permission', 'answered', 'task']);

/**
 * The parts of an exchange in the order they are read.
 *
 * Between two of Claude's messages the steps are one block and the
 * subagents that finished are one after it, however they came in turns. A
 * call that made or removed a worktree stands between the steps as a card,
 * and one that showed a file is left to the file's own.
 *
 * @param items - The exchange's items, oldest first.
 * @param omitted - How many steps before them are not loaded.
 * @param eventOf - What a call did to a worktree; null when nothing.
 * @returns The parts; a key names the first item in one, so it keeps its
 *   place as items are added. The first steps have a key of their own:
 *   what they begin with is left out as more come.
 */
export function parts<E>(
	items: Item[],
	omitted: number,
	eventOf: (item: Item) => E | null
): Part<E>[] {
	const out: Part<E>[] = [];
	let run: Item[] = [];
	let agents: Item[] = [];
	let left = omitted;
	const flushSteps = () => {
		if (!run.length) return;
		const first = out.every((p) => p.kind !== 'steps');
		out.push({ kind: 'steps', key: first ? 's' : `s${run[0].id}`, items: run, omitted: left });
		run = [];
		left = 0;
	};
	const flush = () => {
		flushSteps();
		if (agents.length) out.push({ kind: 'agents', key: `a${agents[0].id}`, items: agents });
		agents = [];
	};
	// NOTE: a call from before the hub kept proposals has no line that stands for it
	const proposed = new Set(items.flatMap((item) => (item.kind === 'proposal' ? [item.name] : [])));
	for (const item of items) {
		if (isShowing(item) || isProposing(item, proposed)) continue;
		const event = eventOf(item);
		if (event) {
			flushSteps();
			out.push({ kind: 'worktree', key: `w${item.id}`, item, event });
		} else if (STEPS.has(item.kind)) run.push(item);
		else if (item.kind === 'subagent') agents.push(item);
		else {
			flush();
			out.push({ kind: 'item', key: `i${item.id}`, item });
		}
	}
	flush();
	return out;
}
