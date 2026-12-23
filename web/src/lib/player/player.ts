// The players' arithmetic (`player/track.svelte.ts`, `components/player/`):
// times as a clock, the picture of a recording as bars, where a click or a
// key moves the playback, the part that loops, the speeds, which recordings
// get a picture, a still's name, and what a failed one says. Nothing here
// holds state or imports anything, so the tests read it too.

/** The speeds to pick from; 1 is as recorded. */
export const RATES = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2] as const;

/** Seconds an arrow key moves the playback. */
export const STEP_S = 5;

/** The shortest part that loops, in seconds. */
export const PART_MIN_S = 0.2;

/** A video's frame, in seconds, until its own rate is seen: 30 a second. */
export const FRAME_S = 1 / 30;

/** Points of a recording's picture kept per file; a player shows fewer. */
export const PEAKS = 600;

/** A recording up to this size gets a picture (it is fetched whole for it). */
export const WAVE_MAX_BYTES = 8 * 1024 * 1024;

/** NOTE: Chromium decodes a whole file at its own rate before it resamples:
 * about 11 MB of memory a minute of 48 kHz, twice that in stereo. A longer
 * recording gets no picture. */
export const WAVE_MAX_SECONDS = 5 * 60;

/** A recording whose length the browser cannot tell (one made in a browser
 * often says none) gets a picture up to this size only: a minute of the
 * most compressed speech is about 120 kB. */
export const WAVE_UNKNOWN_MAX_BYTES = 1024 * 1024;

/** NOTE: `MediaError.code` (HTML §4.8.11.1); named here so the tests need no DOM. */
const MEDIA_ERR_NETWORK = 2;
const MEDIA_ERR_DECODE = 3;

/** Why a recording does not play. */
export type Problem = 'gone' | 'unplayable' | 'unreachable';

/** What a player says of each {@link Problem}. */
export const PROBLEMS: Record<Problem, string> = {
	gone: 'The hub no longer has this file, or its link ran out: reload the page.',
	unplayable: 'This browser cannot play this kind of file.',
	unreachable: 'The hub cannot be reached: try again once it is.'
};

/**
 * A time as a player shows it.
 *
 * @param seconds - The time; rounded down to the second.
 * @returns `m:ss`, or `h:mm:ss` from an hour on; `–:––` for a time not
 *   known (NaN, infinite or negative), as a recording whose length the
 *   browser has not read yet.
 *
 * @example
 * clock(7) // '0:07'
 * clock(3723.9) // '1:02:03'
 * clock(Infinity) // '–:––'
 */
export function clock(seconds: number): string {
	if (!Number.isFinite(seconds) || seconds < 0) return '–:––';
	const s = Math.floor(seconds);
	const two = (n: number) => String(n).padStart(2, '0');
	const h = Math.floor(s / 3600);
	const m = Math.floor((s % 3600) / 60);
	return h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
}

/**
 * The loudness of a recording along its length: the largest swing in each
 * of `buckets` equal stretches, over every channel.
 *
 * @param channels - The decoded samples, a list per channel (-1 to 1).
 * @param buckets - How many stretches.
 * @returns `buckets` values from 0 to 1, the loudest stretch 1; all 0 for
 *   silence, an empty recording or no channel.
 *
 * @example
 * peaks([new Float32Array([0, 0.5, 0, -0.25])], 2) // [1, 0.5]
 */
export function peaks(channels: readonly Float32Array[], buckets: number): number[] {
	const out = new Array<number>(Math.max(0, Math.floor(buckets))).fill(0);
	const length = channels[0]?.length ?? 0;
	if (!out.length || !length) return out;
	for (let b = 0; b < out.length; b++) {
		const from = Math.floor((b * length) / out.length);
		const to = Math.max(from + 1, Math.floor(((b + 1) * length) / out.length));
		let top = 0;
		for (const data of channels)
			for (let i = from; i < to && i < data.length; i++) {
				const v = Math.abs(data[i]);
				if (v > top) top = v;
			}
		out[b] = top;
	}
	const loudest = Math.max(...out);
	return loudest > 0 ? out.map((v) => v / loudest) : out;
}

/**
 * A picture's values made into `n` bars: each bar the largest value it
 * covers, so a short loud moment stays seen.
 *
 * @param values - The picture, as {@link peaks} gives it.
 * @param n - How many bars there is room for.
 * @returns `n` values; fewer bars than values merge them, more repeat
 *   them; none for an empty picture or no room.
 *
 * @example
 * bars([0.1, 0.9, 0.2, 0.4], 2) // [0.9, 0.4]
 */
export function bars(values: readonly number[], n: number): number[] {
	const count = Math.max(0, Math.floor(n));
	if (!values.length || !count) return [];
	return Array.from({ length: count }, (_, b) => {
		const from = Math.floor((b * values.length) / count);
		const to = Math.max(from + 1, Math.floor(((b + 1) * values.length) / count));
		return Math.max(...values.slice(from, to));
	});
}

/**
 * Where along a bar a pointer is.
 *
 * @param x - The pointer's x (CSS pixels, as `clientX`).
 * @param left - The bar's left edge, the same way.
 * @param width - The bar's width.
 * @returns 0 at the left edge to 1 at the right, held to that range; 0
 *   for a bar with no width.
 */
export function fraction(x: number, left: number, width: number): number {
	if (!(width > 0)) return 0;
	return Math.min(1, Math.max(0, (x - left) / width));
}

/**
 * Where a key pressed on the seek bar moves the playback, as a slider's
 * keys do: the arrows by {@link STEP_S}, Page Up and Page Down by a tenth,
 * Home and End to the ends.
 *
 * @param key - `KeyboardEvent.key`.
 * @param at - Where the playback is, in seconds.
 * @param length - The recording's length, in seconds.
 * @returns The new place within the recording, or null for a key that
 *   does not move it and for a recording whose length is not known.
 *
 * @example
 * moveBy('ArrowRight', 10, 60) // 15
 * moveBy('End', 10, 60) // 60
 * moveBy('a', 10, 60) // null
 */
export function moveBy(key: string, at: number, length: number): number | null {
	if (!Number.isFinite(length) || length <= 0) return null;
	const tenth = length / 10;
	const to =
		key === 'ArrowRight' || key === 'ArrowUp'
			? at + STEP_S
			: key === 'ArrowLeft' || key === 'ArrowDown'
				? at - STEP_S
				: key === 'PageUp'
					? at + tenth
					: key === 'PageDown'
						? at - tenth
						: key === 'Home'
							? 0
							: key === 'End'
								? length
								: null;
	return to === null ? null : Math.min(length, Math.max(0, to));
}

/** A stretch of a file, in seconds from its start. */
export type Part = { from: number; to: number };

/**
 * The part between two places, for it to loop.
 *
 * @param a - One end, in seconds.
 * @param b - The other; either may come first.
 * @param length - The file's length.
 * @returns The part in order and within the file, or null for one shorter
 *   than {@link PART_MIN_S} and for a file whose length is not known.
 *
 * @example
 * partOf(8, 3, 60) // { from: 3, to: 8 }
 * partOf(3, 3.1, 60) // null
 */
export function partOf(a: number, b: number, length: number): Part | null {
	if (!Number.isFinite(length) || length <= 0) return null;
	const held = (x: number) => Math.min(length, Math.max(0, x));
	const [from, to] = [held(Math.min(a, b)), held(Math.max(a, b))];
	return to - from >= PART_MIN_S ? { from, to } : null;
}

/**
 * A part with one of its ends moved: the end stops short of the other one.
 *
 * @param part - The part as it is.
 * @param end - Which end moves.
 * @param to - Where to, in seconds.
 * @param length - The file's length.
 * @returns The new part, never shorter than {@link PART_MIN_S} in a file
 *   that is longer than that.
 *
 * @example
 * moveEnd({ from: 3, to: 8 }, 'from', 5, 60) // { from: 5, to: 8 }
 * moveEnd({ from: 3, to: 8 }, 'from', 20, 60) // { from: 7.8, to: 8 }
 */
export function moveEnd(part: Part, end: 'from' | 'to', to: number, length: number): Part {
	return end === 'from'
		? { from: Math.max(0, Math.min(to, part.to - PART_MIN_S)), to: part.to }
		: { from: part.from, to: Math.min(length, Math.max(to, part.from + PART_MIN_S)) };
}

/** What a key does on a player, wherever in it the focus is. */
export type Command =
	| { do: 'toggle' }
	| { do: 'mute' }
	| { do: 'fullscreen' }
	| { do: 'step'; by: -1 | 1 }
	| { do: 'skip'; by: -1 | 1 };

/**
 * What a key pressed on a player asks for.
 *
 * @param key - `KeyboardEvent.key`.
 * @returns Space and K play or pause, M mutes, F fills the screen, `,` and
 *   `.` go a frame back and on, Left and Right skip {@link STEP_S}; null
 *   for any other key.
 *
 * @example
 * command(' ') // { do: 'toggle' }
 * command('.') // { do: 'step', by: 1 }
 */
export function command(key: string): Command | null {
	switch (key.toLowerCase()) {
		case ' ':
		case 'k':
			return { do: 'toggle' };
		case 'm':
			return { do: 'mute' };
		case 'f':
			return { do: 'fullscreen' };
		case ',':
			return { do: 'step', by: -1 };
		case '.':
			return { do: 'step', by: 1 };
		case 'arrowleft':
			return { do: 'skip', by: -1 };
		case 'arrowright':
			return { do: 'skip', by: 1 };
		default:
			return null;
	}
}

/**
 * How much a bar of the picture grows as the playhead passes it.
 *
 * @param distance - How many bars it is from the playhead.
 * @returns 0 for a bar far from it, up to 1 for the one under it.
 */
export function swell(distance: number): number {
	const d = distance / 3;
	return Math.abs(d) > 3 ? 0 : Math.exp(-d * d);
}

/**
 * The name of a still taken from a video: the video's, and where in it.
 *
 * @param name - The video's name.
 * @param at - Where the still is, in seconds.
 * @returns A file name Claude reads the moment from.
 *
 * @example
 * stillName('cart e2e.webm', 72.46) // 'cart e2e-at-1m12.4s.jpg'
 */
export function stillName(name: string, at: number): string {
	const stem = name.replace(/\.[^.]+$/, '') || 'video';
	const tenths = Math.floor(Math.max(0, Number.isFinite(at) ? at : 0) * 10 + 1e-6);
	return `${stem}-at-${Math.floor(tenths / 600)}m${String(Math.floor((tenths % 600) / 10)).padStart(2, '0')}.${tenths % 10}s.jpg`;
}

/**
 * Whether a recording gets a picture of its sound, asked once the browser
 * has read what it says of itself.
 *
 * @param bytes - Its size, when known.
 * @param seconds - Its length as the browser read it: NaN, infinite or 0
 *   when the recording does not say.
 * @returns True up to {@link WAVE_MAX_BYTES} and {@link WAVE_MAX_SECONDS};
 *   of a length not known, up to {@link WAVE_UNKNOWN_MAX_BYTES}; false for
 *   a size not known.
 *
 * @example
 * waveFits(750_000, 24) // true
 * waveFits(750_000, Infinity) // true
 * waveFits(4_000_000, Infinity) // false
 */
export function waveFits(bytes: number | undefined, seconds: number): boolean {
	if (bytes === undefined) return false;
	if (!Number.isFinite(seconds) || seconds <= 0) return bytes <= WAVE_UNKNOWN_MAX_BYTES;
	return bytes <= WAVE_MAX_BYTES && seconds <= WAVE_MAX_SECONDS;
}

/**
 * Why a recording the browser would not play does not.
 *
 * @param code - The element's `MediaError.code`.
 * @param status - What the hub answered when its link was asked again,
 *   or null when it could not be reached (or was not asked).
 * @returns `unplayable` for bytes the browser could not decode;
 *   `unreachable` without an answer, for a proxy's 5xx (a hub restarting)
 *   and for a broken transfer of a file the hub still has; `gone` for a
 *   refusal (an expired link and a removed file are both a 404);
 *   `unplayable` when the hub has it and the browser does not take it.
 *
 * @example
 * problemOf(4, 404) // 'gone'
 * problemOf(4, 502) // 'unreachable'
 * problemOf(4, 200) // 'unplayable'
 * problemOf(2, 200) // 'unreachable'
 */
export function problemOf(code: number, status: number | null): Problem {
	if (code === MEDIA_ERR_DECODE) return 'unplayable';
	if (status === null || status >= 500) return 'unreachable';
	if (status >= 400) return 'gone';
	return code === MEDIA_ERR_NETWORK ? 'unreachable' : 'unplayable';
}
