// The audio player's arithmetic (`audio/track.svelte.ts`,
// `components/audio/`): times as a clock, the picture of a recording as
// bars, where a click or a key moves the playback, the speeds, which
// recordings get a picture, and what a failed one says. Nothing here holds
// state or imports anything, so the tests read it too.

/** The speeds the speed button steps through, in order; 1 comes first. */
export const RATES = [1, 1.25, 1.5, 2, 0.75] as const;

/** Seconds an arrow key moves the playback. */
export const STEP_S = 5;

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
	gone: 'The hub no longer has this recording, or its link ran out: reload the page.',
	unplayable: 'This browser cannot play this kind of recording.',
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

/**
 * The speed after `rate` in {@link RATES}.
 *
 * @param rate - The speed now.
 * @returns The next one, the first after the last; 1 for a speed that is
 *   not among them.
 */
export function nextRate(rate: number): number {
	const at = RATES.findIndex((r) => r === rate);
	return at < 0 ? 1 : RATES[(at + 1) % RATES.length];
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
