// Zooming into a picture (`components/app/ZoomPicture.svelte`): how far
// in, where the picture then lies in its frame, and what the fingers and
// the wheel make of it. Points and offsets are CSS pixels from the middle
// of the frame. Nothing here holds state or imports anything, so the
// tests read it too.

export type Point = { x: number; y: number };
export type Size = { width: number; height: number };

/** How a picture lies in its frame: so many times its fitted size, moved by `x` and `y`. */
export type View = Point & { scale: number };

/** The whole picture, in the middle. */
export const FIT: View = { scale: 1, x: 0, y: 0 };

/** Let go of below this, a picture goes back to {@link FIT}: so near to it, nobody sees why a swipe only moves the picture. */
export const NEARLY_FIT = 1.1;

/** A press that moves less than this (CSS pixels) is a tap. */
export const TAP_PX = 8;

const DOUBLE_MS = 300;
const DOUBLE_PX = 30;

const between = (least: number, n: number, most: number) => Math.min(Math.max(n, least), most);

/** How many times its fitted size a picture's own size is. */
const own = (fitted: Size, natural: Size) => (fitted.width ? natural.width / fitted.width : 1);

/**
 * How far in a picture goes.
 *
 * @param fitted - Its size on the page when all of it shows.
 * @param natural - Its own size, in its pixels.
 * @returns The largest scale: twice its own size, and at least 8.
 */
export const largest = (fitted: Size, natural: Size): number =>
	Math.max(8, 2 * own(fitted, natural));

/**
 * How far in a double tap and the button go.
 *
 * @param fitted - Its size on the page when all of it shows.
 * @param natural - Its own size, in its pixels.
 * @returns The scale of its own size, kept between 2 and 4.
 */
export const closer = (fitted: Size, natural: Size): number => between(2, own(fitted, natural), 4);

/**
 * Zooms, with what is under a point staying under it.
 *
 * @param view - How the picture lies now.
 * @param scale - The scale asked for; kept between 1 and `most`.
 * @param at - The point.
 * @param most - The largest scale ({@link largest}).
 */
export function zoomAt(view: View, scale: number, at: Point, most: number): View {
	const to = between(1, scale, most);
	const by = to / view.scale;
	return { scale: to, x: at.x - (at.x - view.x) * by, y: at.y - (at.y - view.y) * by };
}

/**
 * What two fingers make of a picture: it grows and shrinks with the space
 * between them and goes where their middle goes.
 *
 * @param view - How the picture lies now.
 * @param from - Where the two fingers were.
 * @param to - Where they are now.
 * @param most - The largest scale ({@link largest}).
 */
export function pinch(
	view: View,
	from: readonly [Point, Point],
	to: readonly [Point, Point],
	most: number
): View {
	const apart = ([a, b]: readonly [Point, Point]) => Math.max(1, Math.hypot(a.x - b.x, a.y - b.y));
	const middle = ([a, b]: readonly [Point, Point]) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
	const was = middle(from);
	const now = middle(to);
	const moved = { ...view, x: view.x + now.x - was.x, y: view.y + now.y - was.y };
	return zoomAt(moved, (view.scale * apart(to)) / apart(from), now, most);
}

/**
 * Keeps a picture in its frame: an edge of it comes no further in than
 * the frame's own, and a side that fits stays in the middle.
 *
 * @param view - Where the picture was moved to.
 * @param fitted - Its size on the page when all of it shows.
 * @param frame - The frame's size.
 */
export function held(view: View, fitted: Size, frame: Size): View {
	const x = Math.max(0, (fitted.width * view.scale - frame.width) / 2);
	const y = Math.max(0, (fitted.height * view.scale - frame.height) / 2);
	return { scale: view.scale, x: between(-x, view.x, x), y: between(-y, view.y, y) };
}

/**
 * What a turn of the wheel multiplies the scale by.
 *
 * @param event - The wheel's event; a trackpad's pinch is one with
 *   `ctrlKey` and small steps.
 * @returns More than 1 for a turn away from the hand; at most a quarter
 *   or so either way for one event, however far it says it went.
 */
export function wheelBy(event: Pick<WheelEvent, 'deltaY' | 'deltaMode' | 'ctrlKey'>): number {
	const pixels = event.deltaY * ([1, 25, 500][event.deltaMode] ?? 1);
	return Math.exp(between(-0.25, -pixels * (event.ctrlKey ? 0.01 : 0.002), 0.25));
}

/** A tap: where, and when (ms). */
export type Tap = Point & { at: number };

/**
 * Whether a tap is the second of a double one.
 *
 * @param first - The tap before it, if any.
 * @param second - The tap.
 */
export const isDouble = (first: Tap | null, second: Tap): boolean =>
	first !== null &&
	second.at - first.at <= DOUBLE_MS &&
	Math.hypot(second.x - first.x, second.y - first.y) <= DOUBLE_PX;
