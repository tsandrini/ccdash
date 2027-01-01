// Where the two panels beside a page go: the sessions on its left, and a
// session's dock. What fits is a matter of the window, so each shape of
// window has its own answer. Plain functions, apart from `shell.svelte.ts`,
// which asks the screen and keeps what you picked.

/** The shapes of a window wider than a phone: `upright` is taller than wide. */
export type Shape = 'wide' | 'small' | 'upright';
/** The sessions stay beside the page, or slide over it when asked for. */
export type PanePlace = 'stays' | 'over';
/** The dock has a column, a row under the chat, a window of its own, or slides over the chat. */
export type DockPlace = 'right' | 'bottom' | 'float' | 'over';
/** The floating dock: how far right and down it is in the room it has
 * (0 to 1, so it keeps to its corner when the window grows), and its size in rem. */
export type Box = { x: number; y: number; w: number; h: number };
export type Places = {
	pane: PanePlace;
	/** The sessions that stay are shown. */
	shown: boolean;
	dock: DockPlace;
	box: Box;
};

const BOX: Box = { x: 1, y: 0, w: 26, h: 34 };
/** What each shape starts with. */
export const USUAL: Record<Shape, Places> = {
	wide: { pane: 'stays', shown: true, dock: 'right', box: BOX },
	small: { pane: 'stays', shown: true, dock: 'over', box: BOX },
	upright: { pane: 'stays', shown: true, dock: 'over', box: BOX }
};
export const DOCKS = Object.keys({
	right: 1,
	bottom: 1,
	float: 1,
	over: 1
} satisfies Record<DockPlace, 1>) as DockPlace[];

/** A window's shape, from its size in pixels. */
export const shapeOf = (width: number, height: number): Shape =>
	height > width ? 'upright' : width >= 1280 ? 'wide' : 'small';

/** In rem: the rail, the sessions as they usually are, the dock's bar. */
export const RAIL = 4.5;
export const PANE: Record<Shape, number> = { wide: 18, small: 18, upright: 15 };
const BAR = 2.5;
/** The least a dock and the chat beside it are of use with. */
const DOCK_LEAST = 18;
const CHAT_LEAST = 23;

/** Below this, in pixels, a window is a phone's; CSS has the same as `md`. */
const PHONE = 768;
/** A window lower than this (in rem) has no height for the rail, unless it is a wide one. */
const LOW = 30;

/**
 * Whether a window has room for one thing at a time: a phone, one on its
 * side, or a window or a text size that leaves room for the chat alone.
 *
 * @param width - The window's, in pixels.
 * @param height - The same, without a keyboard on the screen.
 * @param rem - One rem, in pixels: larger text leaves less room.
 */
export const oneAtATime = (width: number, height: number, rem: number): boolean =>
	width < PHONE ||
	width / rem < RAIL + PANE.upright + CHAT_LEAST ||
	(height / rem < LOW && width < 1024);

/** Whether a dock fits beside the chat in a page of `room` rem. */
export const fitsBeside = (room: number): boolean => room >= CHAT_LEAST + DOCK_LEAST + BAR;

/** What was kept of a shape's places, as far as it still means something. */
export function placesOf(kept: unknown, usual: Places): Places {
	const was = (kept && typeof kept === 'object' ? kept : {}) as Record<string, unknown>;
	const box = was.box as Box | undefined;
	return {
		pane: was.pane === 'stays' || was.pane === 'over' ? was.pane : usual.pane,
		shown: typeof was.shown === 'boolean' ? was.shown : usual.shown,
		dock: DOCKS.find((d) => d === was.dock) ?? usual.dock,
		box:
			box && [box.x, box.y, box.w, box.h].every((n) => Number.isFinite(n) && n >= 0)
				? { x: Math.min(1, box.x), y: Math.min(1, box.y), w: box.w, h: box.h }
				: usual.box
	};
}

/** A rectangle in pixels. */
export type Rect = { left: number; top: number; width: number; height: number };
/** The least a floating dock measures, in rem. */
export const LEAST = { w: 16, h: 10 };
const clamp = (n: number, min: number, max: number) => Math.max(min, Math.min(n, max));

/** Where a floating dock is in the room it has (`free`), in pixels. */
export function rectOf(box: Box, free: Rect, rem: number): Rect {
	const width = clamp(box.w * rem, LEAST.w * rem, Math.max(LEAST.w * rem, free.width));
	const height = clamp(box.h * rem, LEAST.h * rem, Math.max(LEAST.h * rem, free.height));
	return {
		left: free.left + Math.max(0, free.width - width) * box.x,
		top: free.top + Math.max(0, free.height - height) * box.y,
		width,
		height
	};
}

/** The same the other way; what reaches out of the room comes back into it. */
export function boxOf(rect: Rect, free: Rect, rem: number): Box {
	const part = (at: number, rest: number) => (rest > 0 ? clamp(at / rest, 0, 1) : 0);
	return {
		x: part(rect.left - free.left, free.width - rect.width),
		y: part(rect.top - free.top, free.height - rect.height),
		w: rect.width / rem,
		h: rect.height / rem
	};
}

/** The edges of a floating dock that are dragged: `n`, `se`, … as in a compass. */
export type Edges = 'n' | 'e' | 's' | 'w' | 'ne' | 'nw' | 'se' | 'sw';

/** A floating dock once its `edges` moved by `x`, `y`, held to the room it has. */
export function stretched(
	rect: Rect,
	edges: Edges,
	x: number,
	y: number,
	free: Rect,
	rem: number
): Rect {
	let { left, top } = rect;
	let [right, bottom] = [left + rect.width, top + rect.height];
	const [w, h] = [LEAST.w * rem, LEAST.h * rem];
	if (edges.includes('w')) left = clamp(left + x, free.left, right - w);
	if (edges.includes('e')) right = clamp(right + x, left + w, free.left + free.width);
	if (edges.includes('n')) top = clamp(top + y, free.top, bottom - h);
	if (edges.includes('s')) bottom = clamp(bottom + y, top + h, free.top + free.height);
	return { left, top, width: right - left, height: bottom - top };
}

/** How near an edge of the page a dragged dock is taken by it, in rem. */
const NEAR = 4;

/**
 * The edge a dock that is being dragged would go to.
 *
 * @param x - The pointer, in the page.
 * @param y - The same.
 * @param page - The page's size, in pixels.
 * @param rem - One rem, in pixels.
 * @returns The place; null where it stays floating.
 */
export function edgeAt(
	x: number,
	y: number,
	page: { width: number; height: number },
	rem: number
): 'right' | 'bottom' | null {
	const [right, bottom] = [page.width - x, page.height - y];
	if (Math.min(right, bottom) > NEAR * rem) return null;
	return right < bottom ? 'right' : 'bottom';
}
