// The shell's shape on this screen. The rail and its pane are one idea in
// two sizes: on a phone the rail lies at the bottom as a tab bar, whose
// sheet has the views' pages; everywhere else the pane stands beside the
// rail or slides over the page, as you picked it for windows of this shape
// (`places.ts`). So does a session's dock. Kept by this browser, whose
// windows may be on screens of different shapes.

import { tick } from 'svelte';
import { MediaQuery } from 'svelte/reactivity';
import { browser } from '$app/env';
import {
	fitsBeside,
	oneAtATime,
	PANE,
	placesOf,
	RAIL,
	shapeOf,
	USUAL,
	type DockPlace,
	type Places,
	type Shape
} from './places';
import { prefs } from './prefs.svelte';
import { sizes } from './sizes.svelte';

const KEY = 'ccdash.places';
/** Before each shape had its own: the pane was shown or not. */
const WAS_KEY = 'ccdash.sidebar';
/** Less of the height than this is left: a keyboard is on the screen. */
const KEYBOARD = 0.75;

function kept(): Partial<Record<Shape, unknown>> {
	if (!browser) return {};
	try {
		const all = JSON.parse(localStorage.getItem(KEY) || 'null');
		if (all && typeof all === 'object') return all;
	} catch {
		// NOTE: junk is as good as nothing
	}
	const away = { shown: false };
	return localStorage.getItem(WAS_KEY) === 'off' ? { wide: away, small: away } : {};
}

class Shell {
	#roomy = new MediaQuery('min-width: 1024px', true);
	#touch = new MediaQuery('pointer: coarse', false);
	/** `full`: the height without a keyboard on the screen. */
	#window = $state.raw({ width: 1280, height: 800, full: 800 });
	#places = $state.raw(
		Object.fromEntries(
			Object.entries(USUAL).map(([shape, usual]) => [
				shape,
				placesOf(kept()[shape as Shape], usual)
			])
		) as Record<Shape, Places>
	);
	#opener: Element | null = null;
	/** The pane is over the page. */
	peek = $state(false);

	constructor() {
		if (!browser) return;
		this.#measure();
		addEventListener('resize', () => this.#measure());
	}
	#measure() {
		const { innerWidth: width, innerHeight: height } = window;
		const was = this.#window;
		// NOTE: a keyboard takes height only, and must not turn an upright tablet on its side
		const full = this.#touch.current && width === was.width ? Math.max(was.full, height) : height;
		this.#window = { width, height, full };
	}

	/** There is room for one thing at a time: the phone's layout. */
	get phone(): boolean {
		return browser && oneAtATime(this.#window.width, this.#window.full, this.rem);
	}
	/** Wide enough for the page's own columns. */
	get roomy(): boolean {
		return this.#roomy.current;
	}
	/** The shape of this window; a phone's is none of these. */
	get shape(): Shape {
		return shapeOf(this.#window.width, this.#window.full);
	}
	/** What is where in windows of this shape. */
	get places(): Places {
		return this.#places[this.shape];
	}
	/** Changes that, for this shape only. */
	place(changes: Partial<Places>) {
		const shape = this.shape;
		const next = { ...this.#places[shape], ...changes };
		this.#places = { ...this.#places, [shape]: next };
		// NOTE: a window of another shape may have kept its own meanwhile
		localStorage.setItem(KEY, JSON.stringify({ ...kept(), [shape]: next }));
	}
	/** They are as they usually are in a window of this shape. */
	get usual(): boolean {
		const { pane, dock } = this.places;
		return pane === USUAL[this.shape].pane && dock === USUAL[this.shape].dock;
	}

	/** Puts both where they usually are in a window of this shape. */
	reset() {
		const { pane, dock, box } = USUAL[this.shape];
		this.place({ pane, dock, box, shown: true });
	}

	/** A column's name for its kept size: an upright window has sizes of its own. */
	sized(name: string): string {
		return this.shape === 'upright' ? `${name}-upright` : name;
	}

	/** The keyboard of a touch screen is up. */
	get typing(): boolean {
		return this.#touch.current && this.#window.height < this.#window.full * KEYBOARD;
	}

	/** The pane stands beside the page. */
	get docked(): boolean {
		return !this.phone && this.places.pane === 'stays' && this.places.shown;
	}

	/** One rem, in pixels. */
	get rem(): number {
		return (16 * prefs.textScale) / 100;
	}

	/** What the rail and the pane leave the page, in rem. */
	get room(): number {
		const pane = sizes.of(this.sized('pane')) ?? PANE[this.shape];
		return this.#window.width / this.rem - RAIL - (this.docked ? pane : 0);
	}

	/** Where a session's dock is; a phone has it over the page. */
	get dock(): DockPlace {
		if (this.phone) return 'over';
		const { dock } = this.places;
		return dock === 'right' && this.notThere(dock) ? 'over' : dock;
	}
	/** The edge of the page the dock's buttons are at. Null for a dock that has
	 * none: they are in it, and a button in the bar above the page shows it. */
	get bar(): 'right' | 'bottom' | null {
		const { dock } = this;
		return dock === 'right' || dock === 'bottom' ? dock : null;
	}
	/** Why the dock cannot be there now; undefined when it can. */
	notThere(place: DockPlace): string | undefined {
		if (place !== 'right' || fitsBeside(this.room)) return undefined;
		return this.docked
			? 'Too narrow for both: put the sessions away first'
			: 'This window is too narrow for it';
	}

	/** Shows the pane, or puts it away, the way it is here. */
	togglePane() {
		if (this.places.pane === 'stays') this.place({ shown: !this.places.shown });
		else if (this.peek) this.closePane();
		else this.#open();
	}
	/** The pane stays beside the page from now on, or slides over it. */
	pinPane(stays: boolean) {
		this.place({ pane: stays ? 'stays' : 'over', shown: true });
		// NOTE: it stays in sight, so you see what changed
		if (stays) this.peek = false;
		else this.#open();
	}
	#open() {
		this.#opener = document.activeElement;
		this.peek = true;
	}

	/** Closes the pane over the page and gives the focus back. */
	closePane() {
		this.peek = false;
		void tick().then(() => this.#opener instanceof HTMLElement && this.#opener.focus());
	}
}

export const shell = new Shell();
