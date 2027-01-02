// A terminal that several browsers are on has one size, that of the
// browser it is used from. The others show it at that size, with smaller
// text where it would not fit.

/** A terminal's size in characters. */
export type Grid = { cols: number; rows: number };

/** The smallest text a browser goes down to; what is wider then scrolls. */
export const SMALLEST = 6;

/**
 * The text size at which a shell of another browser's size fits here.
 *
 * @param font - The text size used here otherwise.
 * @param room - What fits here at that size.
 * @param shell - The shell's size.
 * @returns The size in px, in quarters; never above `font`.
 *
 * @example
 * followFont(13, { cols: 80, rows: 40 }, { cols: 160, rows: 40 }) // 6.5
 */
export function followFont(font: number, room: Grid, shell: Grid): number {
	const scale = Math.min(1, room.cols / shell.cols, room.rows / shell.rows);
	return Math.max(SMALLEST, Math.floor(font * scale * 4) / 4);
}

/** What a terminal answers by itself: where the cursor is, what it can do,
 * its colours, that it got or lost the focus. */
// eslint-disable-next-line no-control-regex
const ANSWER = /^\x1b(?:\[[?>\d;]*(?:[cRnIO]|\$y)|[\]P])/;
/** The mouse over a program that asked to hear of it. */
// eslint-disable-next-line no-control-regex
const MOUSE = /^\x1b\[(?:<[\d;]+[Mm]|M)/;

/** Whether `data`, as xterm hands it over, is an answer of the terminal's own and not typed. */
export const isAnswer = (data: string): boolean => ANSWER.test(data);

/**
 * Whether `data` stays here while another browser sizes the shell: a
 * program would take the answers of a second terminal for keys, and a mouse
 * that only passes over is not the use of the shell.
 */
export const staysHere = (data: string): boolean => ANSWER.test(data) || MOUSE.test(data);
