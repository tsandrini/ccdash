// What a background task tells Claude when it ends, in the few words its
// line has room for, and the step that had started it.

import type { Exchange, Item } from './api/types';

type Tool = Extract<Item, { kind: 'tool' }>;

/** How something ended: `text` stands after its name, `why` is what Claude
 * Code said beyond that. */
export type Ending = { text: string; tone: 'plain' | 'warn' | 'bad'; why?: string };
/** How a command in the background ended, and how long it had run (in ms). */
export type Ended = Ending & { took: number };

/** What the short words say already. */
const SAID = /^(was )?(failed|killed|stopped)( (with|\()? ?exit code -?\d+\)?)?[\s:.]*/;

/**
 * How a background task ended.
 *
 * @param status - Its status as Claude Code says it; null for an event or
 *   a message.
 * @param outcome - Claude Code's own words after the name, such as
 *   `completed (exit code 0)`.
 * @returns The words and their tone: one that went well needs no code.
 */
export function ending(status: string | null, outcome: string): Ending {
	const code = outcome.match(/exit code (-?\d+)/)?.[1];
	const rest = outcome.replace(SAID, '').trim();
	const why = rest ? { why: rest } : {};
	if (status === 'failed')
		return { text: code ? `failed (exit ${code})` : 'failed', tone: 'bad', ...why };
	if (status === 'killed') return { text: 'was killed', tone: 'bad', ...why };
	if (status === 'stopped') return { text: 'was stopped', tone: 'warn', ...why };
	if (status === 'completed' && (!code || code === '0')) return { text: 'finished', tone: 'plain' };
	return { text: outcome, tone: code && code !== '0' ? 'bad' : 'plain' };
}

/**
 * The steps that started the commands whose ends are told, by the exchange
 * that tells it. Claude Code names a command by its description alone: it
 * is the one before with the same that is not told of yet. A call that
 * failed or has an output ran in the foreground.
 *
 * @param exchanges - The chat's exchanges, oldest first.
 * @returns Nothing for one whose step is not loaded, or that could be
 *   several: a wrong one says more than none.
 */
export function begun(exchanges: Exchange[]): Map<number, Tool> {
	const out = new Map<number, Tool>();
	const open = new Map<string, Tool[]>();
	for (const ex of exchanges) {
		const name = ex.task?.source === 'shell' ? ex.task.name : null;
		const steps = (name && open.get(name)) || [];
		if (name && steps.length === 1) {
			out.set(ex.id, steps[0]);
			open.delete(name);
		}
		for (const item of ex.items)
			if (item.kind === 'tool' && item.name === 'Bash' && item.description)
				if (item.ok && !item.output?.trim())
					open.set(item.description, [...(open.get(item.description) ?? []), item]);
	}
	return out;
}

/**
 * How the commands started in the background ended, by the step that
 * started each.
 *
 * @param exchanges - The chat's exchanges, oldest first.
 * @param started - What `begun` found in them.
 */
export function endings(exchanges: Exchange[], started: Map<number, Tool>): Map<number, Ended> {
	const out = new Map<number, Ended>();
	for (const ex of exchanges) {
		const step = started.get(ex.id);
		if (step && ex.task)
			out.set(step.id, { ...ending(ex.task.status, ex.task.summary), took: ex.at - step.at });
	}
	return out;
}
