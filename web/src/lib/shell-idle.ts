// How long a shell may sit idle before its machine ends it, in words and
// as a time. The hub decides the same way (`Shell::is_overdue`).

import type { Shell } from './api/types';

/** The shared setting: the idle hours of a shell with no time of its own; 0 is never. */
export const IDLE_HOURS = 'terminals.idle_hours';

const MINUTE = 60_000;

/** The units a time is said in, with their minutes, the largest last. */
export const UNITS = [
	{ id: 'minutes', mins: 1 },
	{ id: 'hours', mins: 60 },
	{ id: 'days', mins: 24 * 60 }
] as const;
type Unit = (typeof UNITS)[number]['id'];

/** The times offered for a shell, in minutes. */
export const USUAL_MINS = [30, 60, 4 * 60, 12 * 60, 24 * 60, 3 * 24 * 60, 7 * 24 * 60];

/** The longest a shell may be given: a year (`MOST_IDLE_MINS`). */
export const MOST_MINS = 365 * 24 * 60;

type Timed = Pick<Shell, 'doing' | 'timeout_mins'>;

/**
 * The idle minutes after which a shell is ended.
 *
 * @param shell - The shell.
 * @param hours - The shared setting's value.
 * @returns The minutes; 0 when it is kept for good.
 */
export const timeoutOf = (shell: Pick<Shell, 'timeout_mins'>, hours: number): number =>
	shell.timeout_mins ?? hours * 60;

/**
 * When an idle shell is ended if nobody uses it.
 *
 * @param shell - The shell.
 * @param hours - The shared setting's value.
 * @returns The time in ms; null while a command runs, when its machine does
 *   not say, and for one that is kept for good.
 */
export function endsAt(shell: Timed, hours: number): number | null {
	const mins = timeoutOf(shell, hours);
	return shell.doing.is === 'idle' && mins > 0 ? shell.doing.since + mins * MINUTE : null;
}

/**
 * Minutes in the largest unit that says them in a whole number.
 *
 * @param mins - The minutes, more than 0.
 *
 * @example
 * inUnit(90) // { n: 90, unit: 'minutes' }
 * inUnit(1440) // { n: 1, unit: 'days' }
 */
export function inUnit(mins: number): { n: number; unit: Unit } {
	const unit = UNITS.findLast((u) => mins % u.mins === 0) ?? UNITS[0];
	return { n: mins / unit.mins, unit: unit.id };
}

/**
 * The minutes a typed time is: a number and the start of a unit's name,
 * hours where there is none.
 *
 * @param text - What was typed.
 * @returns The minutes; null for what is no time a shell can be given.
 *
 * @example
 * parseTime('45m') // 45
 * parseTime('1.5 h') // 90
 * parseTime('2 days') // 2880
 */
export function parseTime(text: string): number | null {
	const [, n, name] = /^(\d+(?:[.,]\d+)?)\s*([a-z]*)$/i.exec(text.trim()) ?? [];
	const word = (name || 'hours').toLowerCase().replace(/^(min|hr)s?$/, (w) => w[0]);
	const unit = [...UNITS, { id: 'weeks', mins: 7 * 24 * 60 }].find((u) => u.id.startsWith(word));
	if (!n || !unit) return null;
	const mins = Number(n.replace(',', '.')) * unit.mins;
	return Number.isInteger(mins) && mins >= 1 && mins <= MOST_MINS ? mins : null;
}

/** A time in words: `never`, `1 day`, `36 hours`. */
export function timeoutWords(mins: number): string {
	if (mins === 0) return 'never';
	const { n, unit } = inUnit(mins);
	return `${n} ${n === 1 ? unit.slice(0, -1) : unit}`;
}
