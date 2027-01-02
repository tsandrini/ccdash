// What is kept for each monitor: how you arranged the panels there. The
// windows on one monitor share it, those on another never see it. Plain
// functions, apart from `monitor.svelte.ts`, which asks the browser.

import type { Shape } from './places';

/** How one monitor is arranged, by what it is about (`places`, `sizes`, …). */
export type Arrangement = {
	/** When it last changed, in ms. */
	at: number;
	kept: Record<string, unknown>;
};
/** All of them, by the monitor (`keyOf`). */
export type Arrangements = Record<string, Arrangement>;
/** A monitor's size in pixels. */
export type Size = { width: number; height: number };

/** What the browser says about the screen a window is on. */
export type Told = Size & {
	/** Pixels of the screen in one of the page. */
	ratio: number;
	/** Firefox: it says the size in the page's own pixels, which zoom changes. */
	zooms: boolean;
	/** The window's inside. */
	inner: Size;
	fullscreen: boolean;
	touch: boolean;
	/** How the screen is held, `portrait-primary`; some have none. */
	held?: string;
};

/**
 * The monitor's size, the same at every zoom.
 *
 * @returns null where the browser hides it: Firefox that resists
 *   fingerprinting calls the window's inside the screen.
 */
export function monitorOf(told: Told): Size | null {
	const { zooms, inner, touch } = told;
	if (!told.width || !told.height) return null;
	const same = told.width === inner.width && told.height === inner.height;
	if (zooms && same && !told.fullscreen && !touch) return null;
	const by = zooms ? told.ratio : 1;
	const size = { width: Math.round(told.width * by), height: Math.round(told.height * by) };
	// NOTE: an iPad says the same size however it is held
	const upright = told.held?.startsWith('portrait');
	const turned = touch && upright !== undefined && upright !== size.height > size.width;
	return turned ? { width: size.height, height: size.width } : size;
}

/** What rounding may make of one size at another zoom, in pixels. */
const ROUNDED = 3;

/** The name a monitor's arrangement is kept under: two of one size are one kind. */
export function keyOf({ width, height }: Size, known: string[] = []): string {
	const near = known.find((key) => {
		const [w, h] = key.split('x').map(Number);
		return Math.abs(w - width) <= ROUNDED && Math.abs(h - height) <= ROUNDED;
	});
	return near ?? `${width}x${height}`;
}

/** What was kept, as far as it still means something. */
export function arrangementsOf(text: string | null): Arrangements {
	try {
		const all: unknown = JSON.parse(text ?? 'null');
		if (!all || typeof all !== 'object' || Array.isArray(all)) return {};
		return Object.fromEntries(
			Object.entries(all as Arrangements).filter(
				([, one]) => Number.isFinite(one?.at) && one.kept && typeof one.kept === 'object'
			)
		);
	} catch {
		return {};
	}
}

/** Monitors that are remembered; the longest untouched go first. */
const MOST = 12;
/** By session: a monitor seen for the first time has nothing open. */
export const BY_SESSION = ['docks', 'panes'];

/**
 * The arrangements with one for this monitor. Seen for the first time it
 * starts as the one that changed last, and is its own from then on: what
 * you change on one monitor never changes another.
 *
 * @param all - What is kept.
 * @param key - The monitor.
 * @param shape - Its shape: what was kept by shape is the first such monitor's.
 * @param now - The time, in ms.
 * @returns The same object where the monitor has one.
 */
export function withMonitor(
	all: Arrangements,
	key: string,
	shape: Shape,
	now: number
): Arrangements {
	if (all[key]) return all;
	const { [shape]: before, ...rest } = all;
	const newest = Object.entries(rest).sort(([, a], [, b]) => b.at - a.at);
	const last = Object.entries(newest[0]?.[1].kept ?? {});
	const kept = before?.kept ?? Object.fromEntries(last.filter(([n]) => !BY_SESSION.includes(n)));
	return { ...Object.fromEntries(newest.slice(0, MOST - 1)), [key]: { at: now, kept } };
}

const OLD_SIZE = 'ccdash.size.';
const OLD = {
	places: 'ccdash.places',
	side: 'ccdash.side',
	review: 'ccdash.review',
	docks: 'ccdash.dock',
	panes: 'ccdash.pane'
};
/** The pane was shown or not, before each shape had its own. */
const OLD_PANE = 'ccdash.sidebar';
/** Where all of this was kept before monitors had their own. */
export const isOld = (key: string) =>
	key.startsWith(OLD_SIZE) || key === OLD_PANE || Object.values(OLD).includes(key);

/**
 * What was kept by the window's shape, as arrangements under the shape's
 * name, for `withMonitor` to hand to the first monitor of that shape.
 *
 * @param stored - The browser's storage, as it is.
 */
export function carried(stored: Record<string, string>): Arrangements {
	const read = (key: string): Record<string, unknown> | undefined => {
		try {
			const value = JSON.parse(stored[key] ?? 'null');
			return value && typeof value === 'object' ? value : undefined;
		} catch {
			return undefined;
		}
	};
	if (!Object.keys(stored).some(isOld)) return {};
	const UPRIGHT = '-upright';
	const sizes = Object.entries(stored)
		.filter(([key]) => key.startsWith(OLD_SIZE))
		.map(([key, size]) => [key.slice(OLD_SIZE.length), Number(size)] as const);
	const one = (shape: Shape): Arrangement => {
		const away = shape !== 'upright' && stored[OLD_PANE] === 'off';
		const own = sizes.filter(([name]) => name.endsWith(UPRIGHT));
		const mine = [
			...sizes.filter(([name]) => !name.endsWith(UPRIGHT)),
			...(shape === 'upright' ? own.map(([n, s]) => [n.slice(0, -UPRIGHT.length), s]) : [])
		];
		const kept = {
			places: read(OLD.places)?.[shape] ?? (away ? { shown: false } : undefined),
			sizes: Object.fromEntries(mine),
			side: read(OLD.side),
			review: read(OLD.review),
			docks: read(OLD.docks),
			panes: read(OLD.panes)
		};
		return {
			at: 0,
			kept: Object.fromEntries(Object.entries(kept).filter(([, v]) => v !== undefined))
		};
	};
	return { wide: one('wide'), small: one('small'), upright: one('upright') };
}
