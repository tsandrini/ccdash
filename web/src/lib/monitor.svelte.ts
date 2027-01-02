// The monitor this window is on, and how you arranged the panel there: what
// you drag, pin, fold or toggle in place. What you pick as a setting is not
// here: that is the same in every window (`layout.svelte.ts`, `prefs`).
//
// A window never changes while you look at it. A tab you come back to, and
// a window moved to another monitor, take what was last set there.

import { browser } from '$app/env';
import {
	arrangementsOf,
	carried,
	isOld,
	keyOf,
	monitorOf,
	withMonitor,
	type Arrangements,
	type Size
} from './monitors';
import { shapeOf, type Shape } from './places';

const KEY = 'ccdash.monitors';
/** A browser may learn of the new monitor only after the window's new size. */
const LATER_MS = 400;

const ask = (query: string) => matchMedia(query).matches;

class Monitor {
	#now = $state.raw<{ key: string; shape: Shape; size: Size | null }>({
		key: 'wide',
		shape: 'wide',
		size: null
	});
	#takers: (() => void)[] = [];
	/** What the browser said last. */
	#told = '';
	/** Kept here as well, for a browser that refuses to store anything. */
	#all: Arrangements = {};

	constructor() {
		if (!browser) return;
		this.#all = this.#read();
		this.#measure();
		let later: ReturnType<typeof setTimeout> | undefined;
		const look = () => this.#measure() && this.#take();
		addEventListener('resize', () => {
			look();
			clearTimeout(later);
			later = setTimeout(look, LATER_MS);
		});
		addEventListener('focus', look);
		document.addEventListener('visibilitychange', () => {
			if (document.hidden) return;
			this.#measure();
			this.#take();
		});
		// NOTE: behind another tab it is ready before you come back to it
		addEventListener('storage', (e) => {
			if (document.hidden && e.key === KEY) this.#take();
		});
	}

	/** Which one it is; by the window's shape where the browser does not say. */
	get key(): string {
		return this.#now.key;
	}
	/** The monitor's shape, whatever the window's. */
	get shape(): Shape {
		return this.#now.shape;
	}
	/** Its size in words, "3840 × 2160"; null where the browser does not say. */
	get says(): string | null {
		const { size } = this.#now;
		return size && `${size.width} × ${size.height}`;
	}

	/** What is kept of `name` for this monitor now, by whichever window. */
	of(name: string): unknown {
		if (!browser) return undefined;
		return this.#read()[this.#now.key]?.kept[name];
	}

	/**
	 * Keeps a change for this monitor.
	 *
	 * @param name - What it is about.
	 * @param change - Gets what is kept now, which may be another window's.
	 */
	keep(name: string, change: (was: unknown) => unknown) {
		if (!browser) return;
		const { key, shape } = this.#now;
		const all = withMonitor(this.#read(), key, shape, Date.now());
		const kept = { ...all[key].kept, [name]: change(all[key].kept[name]) };
		this.#write({ ...all, [key]: { at: Date.now(), kept } });
	}

	/** Calls `take` now and each time what is kept is to be read again. */
	follow(take: () => void) {
		this.#takers.push(take);
		take();
	}
	#take() {
		for (const take of this.#takers) take();
	}

	#read(): Arrangements {
		try {
			const text = localStorage.getItem(KEY);
			if (text !== null) return arrangementsOf(text);
			const before = carried({ ...localStorage });
			return Object.keys(before).length ? before : this.#all;
		} catch {
			return this.#all;
		}
	}
	#write(all: Arrangements) {
		this.#all = all;
		try {
			localStorage.setItem(KEY, JSON.stringify(all));
			for (const key of Object.keys(localStorage)) if (isOld(key)) localStorage.removeItem(key);
		} catch {
			// a full store: it holds for this window
		}
	}

	/** @returns Whether the window is on another monitor than before. */
	#measure(): boolean {
		const inner = { width: innerWidth, height: innerHeight };
		const size = monitorOf({
			width: screen.width,
			height: screen.height,
			ratio: devicePixelRatio,
			zooms: navigator.userAgent.includes('Firefox/'),
			inner,
			fullscreen: ask('(display-mode: fullscreen)'),
			touch: ask('(pointer: coarse)'),
			held: screen.orientation?.type
		});
		const { width, height } = size ?? inner;
		const shape = shapeOf(width, height);
		// NOTE: each step of a resize comes here, and reading what is kept is not free
		const told = size ? `${width}x${height}` : shape;
		if (told === this.#told) return false;
		this.#told = told;
		const all = this.#read();
		const key = size ? keyOf(size, Object.keys(all)) : shape;
		const same = key === this.#now.key && shape === this.#now.shape;
		this.#now = { key, shape, size };
		const arranged = withMonitor(all, key, shape, Date.now());
		if (arranged !== all) this.#write(arranged);
		return !same;
	}
}

export const monitor = new Monitor();
