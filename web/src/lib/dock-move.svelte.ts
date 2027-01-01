// The dock under the pointer: its head drags it out of its place, to the
// page's right or bottom edge or to anywhere over the page; the edges of a
// floating one size it. Escape puts it back.

import { dock } from './dock.svelte';
import {
	boxOf,
	edgeAt,
	rectOf,
	stretched,
	type Box,
	type DockPlace,
	type Edges,
	type Rect
} from './places';
import { shell } from './shell.svelte';

/** What a hand moves without meaning to, in pixels. */
const SLACK = 6;
/** The air around a floating dock, in rem. */
export const AIR = 0.75;
/** The page a dock moves in: the nearest element around it with this. */
const PAGE = '[data-dock-page]';

type Grab = {
	id: number;
	at: HTMLElement;
	x: number;
	y: number;
	/** What is sized; none: the whole dock moves. */
	edges: Edges | null;
	/** Once it moves: the dock then, and where in it the pointer holds it. */
	rect?: Rect;
	hold: { x: number; y: number };
};

export class DockMove {
	/** Where it floats while it is dragged, and the edge that would take it. */
	now = $state.raw<{ box: Box; edge: 'right' | 'bottom' | null } | null>(null);
	#grab: Grab | null = null;
	#dock: () => HTMLElement | undefined;

	/** @param dock - The dock's element. */
	constructor(dock: () => HTMLElement | undefined) {
		this.#dock = dock;
	}

	#page(): DOMRect | undefined {
		return this.#dock()?.closest(PAGE)?.getBoundingClientRect();
	}
	#free(page: DOMRect): Rect {
		const { rem } = shell;
		return {
			left: AIR * rem,
			top: AIR * rem,
			width: page.width - 2 * AIR * rem,
			height: page.height - 2 * AIR * rem
		};
	}

	/** The pointer goes down on the head, or on one of the edges. */
	down(event: PointerEvent, edges: Edges | null = null) {
		if (event.button !== 0) return;
		if (!edges && (event.target as Element).closest('button, a, input, textarea')) return;
		const at = event.currentTarget as HTMLElement;
		const { pointerId: id, clientX: x, clientY: y } = event;
		this.#grab = { id, at, x, y, edges, hold: { x: 0, y: 0 } };
		// NOTE: an edge has nothing else to be clicked for
		if (edges) at.setPointerCapture(id);
	}
	move(event: PointerEvent) {
		const grab = this.#grab;
		const page = this.#page();
		if (!grab || grab.id !== event.pointerId || !page) return;
		const { rem } = shell;
		const free = this.#free(page);
		const [dx, dy] = [event.clientX - grab.x, event.clientY - grab.y];
		if (!grab.rect) {
			if (Math.hypot(dx, dy) < (grab.edges ? 1 : SLACK)) return;
			grab.rect = rectOf(shell.places.box, free, rem);
			const dock = this.#dock()!.getBoundingClientRect();
			grab.hold = {
				// NOTE: the floating one may be narrower: the pointer stays as far along its head
				x: ((grab.x - dock.left) / dock.width) * grab.rect.width,
				y: grab.y - dock.top
			};
			if (!grab.edges) grab.at.setPointerCapture(grab.id);
		}
		if (grab.edges) {
			const rect = stretched(grab.rect, grab.edges, dx, dy, free, rem);
			this.now = { box: boxOf(rect, free, rem), edge: null };
			return;
		}
		const [x, y] = [event.clientX - page.left, event.clientY - page.top];
		const edge = edgeAt(x, y, page, rem);
		const rect = { ...grab.rect, left: x - grab.hold.x, top: y - grab.hold.y };
		this.now = {
			box: boxOf(rect, free, rem),
			edge: edge && shell.notThere(edge) ? null : edge
		};
	}
	/** It is let go: it stays there, or goes to the edge that took it. */
	drop() {
		const { now } = this;
		const size = this.#grab?.edges;
		this.cancel();
		if (!now) return;
		if (now.edge) putDock(now.edge);
		else putDock(size ? shell.places.dock : 'float', now.box);
	}
	/** Back to where it was. @returns Whether it was being moved. */
	cancel(): boolean {
		const moved = this.now !== null;
		this.#grab = null;
		this.now = null;
		return moved;
	}
}

/**
 * Puts the dock there in windows of this shape, and shows it: who moves it
 * wants to see it, also where it only comes when asked for.
 *
 * @param place - Where to.
 * @param box - Where it floats; left out, where it floated last.
 */
export function putDock(place: DockPlace, box: Box = shell.places.box) {
	dock.wide = false;
	shell.place({ dock: place, box });
	dock.open = true;
}

/** The places in words. */
export const PLACE_NAMES: Record<DockPlace, string> = {
	right: 'On the right',
	bottom: 'At the bottom',
	float: 'Floating',
	over: 'Over the chat'
};
