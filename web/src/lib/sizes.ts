// How wide a column may be, and where a key or a drag takes it. Apart from
// the kept sizes (`sizes.svelte.ts`) and the handle (`ResizeHandle`), so it
// is tested on its own. Kept sizes are in rem, so a column grows with the
// text size as everything else does.

/** What a column may measure, in rem. */
export type Bounds = {
	min: number;
	max?: number;
	/** What the rest of the row keeps, whatever the column was dragged to. */
	keep?: number;
};
/** The same on this screen, in pixels. */
export type Limits = { min: number; max: number };

/** The widest a kept size may be: past it, it is junk. */
const WIDEST = 400;

/**
 * A size as it was kept.
 *
 * @param kept - What the browser's storage has.
 * @returns The size in rem; undefined for none and for what is no size.
 */
export function sizeOf(kept: string | null): number | undefined {
	const size = kept ? Number(kept) : NaN;
	return size > 0 && size <= WIDEST ? size : undefined;
}

/**
 * The bounds on this screen.
 *
 * @param bounds - The column's, in rem.
 * @param room - What the column and the rest of its row share, in pixels.
 * @param rem - One rem, in pixels.
 * @returns The limits; `max` is never under `min`.
 */
export function limitsOf({ min, max, keep }: Bounds, room: number, rem: number): Limits {
	const most = Math.min(
		max === undefined ? Infinity : max * rem,
		keep === undefined ? Infinity : room - keep * rem
	);
	return { min: min * rem, max: Math.max(min * rem, most) };
}

/** A size held to its limits. */
export const within = (size: number, { min, max }: Limits): number =>
	Math.min(Math.max(size, min), max);

/**
 * A kept size as CSS, held to the bounds by the browser: a window that
 * shrinks narrows the column, and one that grows gives it back.
 */
export function cssOf(size: number, { min, max, keep }: Bounds): string {
	const most = [
		...(max === undefined ? [] : [`${max}rem`]),
		...(keep === undefined ? [] : [`100% - ${keep}rem`])
	];
	const held = most.length ? `min(${[`${size}rem`, ...most].join(', ')})` : `${size}rem`;
	return `max(${min}rem, ${held})`;
}

/** The side of the column its handle is on. */
export type Edge = 'left' | 'right' | 'top';

/** A column's size once its edge moved by `x`, `y`. */
export const dragged = (size: number, edge: Edge, x: number, y: number): number =>
	size + (edge === 'right' ? x : edge === 'left' ? -x : -y);

/**
 * Where a key takes a column. The arrows move the edge the way they point,
 * by one rem, with Shift by four; Home and End go to the limits.
 *
 * @param key - The key, as the browser names it.
 * @param shift - Shift is held.
 * @param size - The size now, in pixels.
 * @param edge - The side the handle is on.
 * @param limits - The limits on this screen.
 * @param rem - One rem, in pixels.
 * @returns The size to go to; undefined for a key that is none of these.
 */
export function stepped(
	key: string,
	shift: boolean,
	size: number,
	edge: Edge,
	limits: Limits,
	rem: number
): number | undefined {
	if (key === 'Home') return limits.min;
	if (key === 'End') return Number.isFinite(limits.max) ? limits.max : undefined;
	const by = rem * (shift ? 4 : 1);
	const [back, on] = edge === 'top' ? ['ArrowUp', 'ArrowDown'] : ['ArrowLeft', 'ArrowRight'];
	const move = key === back ? -by : key === on ? by : undefined;
	if (move === undefined) return undefined;
	return within(dragged(size, edge, move, move), limits);
}
