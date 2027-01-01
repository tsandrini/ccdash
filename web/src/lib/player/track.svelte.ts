// A file to play, sound or video: the element that plays it, where the
// playback is, how long the file is, what of it is here, whether it or a
// part of it loops, why it does not play, and the picture of its sound. A
// component makes one per file it shows and destroys it with itself;
// `components/player/` is built on it. A sound's element is the track's
// own; a video's is the one on the page, handed over with `attach`. Nothing
// is asked of the hub until the file is on the screen (`load`, `want`). The
// bytes stream from the link as they play, so a long file starts at once;
// the picture is made of a small sound only, fetched whole once for the
// page's life. One track plays at a time on a page; the speed and the sound
// being off are the page's, the volume the device's (`prefs`), the same for
// every track.

import { prefs } from '#lib/prefs.svelte.js';
import { PEAKS, peaks, problemOf, waveFits, type Part, type Problem } from './player';

/** The track that sounds, or sounded last. */
let sounding: { pause: () => void; tune: () => void } | null = null;
/** The page's speed, and whether its sound is off: the same for every track. */
const page = $state({ rate: 1, muted: false });

/** Where each was left, in seconds, for the page's life. */
// eslint-disable-next-line svelte/prefer-svelte-reactivity
const places = new Map<string, number>();
/** So near its end it starts over. */
const END_S = 1;

let settable: boolean | undefined;
/** Whether a page may set the volume: on an iPhone or iPad only the buttons do. */
export function volumeSettable(): boolean {
	if (settable === undefined) {
		const probe = new Audio();
		probe.volume = 0.5;
		settable = probe.volume === 0.5;
	}
	return settable;
}

/** NOTE: the buffer kept is a sixth of 48 kHz's; the decoding itself takes the file's own rate (`waveFits`) */
const PICTURE_RATE = 8000;
/** A picture's fetch that takes longer is given up (8 MB at 1 Mbit/s take 64 s). */
const FETCH_MS = 90_000;
/** Seconds the phone's lock-screen buttons move by when they do not say. */
const SKIP_S = 10;

/** A recording's picture: its peaks and its length as decoded. */
type Wave = { peaks: number[]; seconds: number };
/** Pictures by recording; null: none can be made of it. */
const waves: Record<string, Promise<Wave | null>> = {};
/** NOTE: one recording fetched and decoded at a time, so a page of them does not take a phone's memory at once. */
let queue: Promise<unknown> = Promise.resolve();

/**
 * The picture of a recording, made once per key.
 *
 * @param key - What tells the recording from others.
 * @param src - Where its bytes are.
 * @returns Its picture, or null when it could not be fetched or decoded.
 */
function waveOf(key: string, src: string): Promise<Wave | null> {
	if (!(key in waves)) {
		const made = queue.then(() => decode(key, src));
		queue = made;
		waves[key] = made;
	}
	return waves[key];
}

async function decode(key: string, src: string): Promise<Wave | null> {
	let bytes: ArrayBuffer;
	try {
		const response = await fetch(src, { signal: AbortSignal.timeout(FETCH_MS) });
		if (!response.ok) throw new Error(String(response.status));
		bytes = await response.arrayBuffer();
	} catch {
		// NOTE: a link that ran out, a hub out of reach, a stalled fetch: asked again by the next link
		delete waves[key];
		return null;
	}
	try {
		const sound = await new OfflineAudioContext(1, 1, PICTURE_RATE).decodeAudioData(bytes);
		const channels = Array.from({ length: sound.numberOfChannels }, (_, i) =>
			sound.getChannelData(i)
		);
		return { peaks: peaks(channels, PEAKS), seconds: sound.duration };
	} catch {
		return null;
	}
}

/** The phone's lock screen and media keys follow `track`. */
function announce(track: Track) {
	if (!('mediaSession' in navigator)) return;
	const session = navigator.mediaSession;
	session.metadata = new MediaMetadata({ title: track.name || 'Recording', artist: 'ccdash' });
	const handlers: [MediaSessionAction, MediaSessionActionHandler | null][] = [
		['play', () => track.play()],
		['pause', () => track.pause()],
		['seekbackward', (d) => track.seek(track.position - (d.seekOffset ?? SKIP_S))],
		['seekforward', (d) => track.seek(track.position + (d.seekOffset ?? SKIP_S))],
		['seekto', (d) => d.seekTime !== undefined && track.seek(d.seekTime)]
	];
	for (const [action, handler] of handlers) {
		try {
			session.setActionHandler(action, handler);
		} catch {
			// NOTE: an action this browser does not know
		}
	}
}

function silence() {
	if (!('mediaSession' in navigator)) return;
	navigator.mediaSession.metadata = null;
	for (const action of ['play', 'pause', 'seekbackward', 'seekforward', 'seekto'] as const) {
		try {
			navigator.mediaSession.setActionHandler(action, null);
		} catch {
			// NOTE: as above
		}
	}
}

const absolute = (src: string) => new URL(src, location.href).href;

/** One file a page may play. */
export class Track {
	/** It was started and not paused (it may be waiting for data). */
	playing = $state(false);
	/** Playing, but waiting for the bytes to go on. */
	waiting = $state(false);
	/** Where the playback is, in seconds. */
	position = $state(0);
	/** The file's length in seconds; 0 while not known. */
	duration = $state(0);
	/** Why it does not play; the next `play` tries again. */
	problem = $state<Problem | null>(null);
	/** Its sound as values from 0 to 1 along its length, once made. */
	wave = $state.raw<number[] | null>(null);
	/** What of it the browser has, in order. */
	buffered = $state.raw<Part[]>([]);
	/** It starts over at its end, or at the end of `part`. */
	loop = $state(false);
	/** The part that loops; null: the whole file. */
	part = $state.raw<Part | null>(null);
	/** Its name, for the lock screen. */
	name = '';

	#media: HTMLMediaElement | null = null;
	/** The element has been given the link: its length is known or on its way. */
	#opened = false;
	/** Asked for before the page's element was there. */
	#early = false;
	#src = '';
	#key = '';
	#bytes: number | undefined;
	#wanted = false;
	/** Asked to play and not paused since: a quiet retry plays on. */
	#wants = false;
	/** Where to go on from once a newer link has been read. */
	#resume: number | null = null;
	#frame = 0;
	#off: (() => void)[] = [];
	readonly #handle = { pause: () => this.pause(), tune: () => this.#tune() };

	/**
	 * @param kind - `audio` plays through an element of its own; `video`
	 *   waits for the page's (`attach`).
	 */
	constructor(readonly kind: 'audio' | 'video' = 'audio') {}

	/** The page's speed (1 is as recorded). */
	get rate(): number {
		return page.rate;
	}

	/** The sound is off, on the whole page. */
	get muted(): boolean {
		return page.muted;
	}

	/** How loud it plays, 0 to 1; 0 while the sound is off. */
	get volume(): number {
		return page.muted ? 0 : prefs.volume;
	}

	/** The element is on its way to a place it was asked for. */
	get seeking(): boolean {
		return this.#media?.seeking ?? false;
	}

	/**
	 * Takes a recording, or a newer link to the one it has.
	 *
	 * @param src - Where its bytes are.
	 * @param options - `key` tells it from other recordings (default: the
	 *   link): a new link with the same key keeps the playback, and is the
	 *   one used when the old one fails; `bytes` is its size, when known (a
	 *   picture is made of a small one only); `name` is said on the lock
	 *   screen.
	 */
	use(src: string, options: { key?: string; bytes?: number; name?: string } = {}) {
		const key = options.key ?? src;
		this.name = options.name ?? '';
		this.#bytes = options.bytes;
		this.#src = src;
		if (key === this.#key) {
			// NOTE: the page fetched a newer link because the old one had run out
			if (this.problem === 'gone' && this.#media && absolute(src) !== this.#media.src) {
				this.problem = null;
				this.#reload();
				if (this.#wants) this.play();
			}
			// NOTE: a picture whose fetch failed is tried again with the newer link
			this.#picture();
			return;
		}
		this.#leave();
		this.#key = key;
		this.#halt();
		this.#wants = false;
		this.#resume = places.get(key) ?? null;
		this.playing = this.waiting = false;
		this.position = this.#resume ?? 0;
		this.duration = 0;
		this.problem = null;
		this.wave = null;
		this.buffered = [];
		this.setLoop(false);
		if (this.#media && this.#opened) {
			this.#media.pause();
			this.#media.src = src;
		}
	}

	/**
	 * Takes the page's element to play a video through.
	 *
	 * @param media - The element; its `src` is the track's to set.
	 * @returns Ends the playback and lets the element's connection go.
	 */
	attach(media: HTMLMediaElement): () => void {
		this.#wire(media);
		if (this.#early) this.#open();
		if (this.#wants) this.play();
		return () => {
			if (this.#media === media) this.destroy();
		};
	}

	/** The file is on the screen: its length is read now. */
	load() {
		this.#open();
	}

	/** As `load`, and its picture is made too, when it gets one. */
	want() {
		this.#wanted = true;
		this.#open();
		this.#picture();
	}

	play() {
		this.#wants = true;
		const audio = this.#open();
		if (!audio) return;
		if (this.problem || audio.error) {
			this.problem = null;
			this.#reload();
		}
		if (sounding !== this.#handle) sounding?.pause();
		sounding = this.#handle;
		this.#tune();
		const part = this.part;
		if (part && (this.position < part.from || this.position >= part.to)) this.#jump(part.from);
		audio.play().catch((e: unknown) => {
			// NOTE: a pause ends a play that was starting; a failed source is the error event's
			if (e instanceof DOMException && e.name === 'NotAllowedError') this.playing = false;
		});
	}

	pause() {
		this.#wants = false;
		this.#media?.pause();
	}

	toggle() {
		if (this.playing) this.pause();
		else this.play();
	}

	/** Moves the playback to `seconds`, held within the file; a place
	 * outside the part that loops lets the part go. */
	seek(seconds: number) {
		if (!this.#media || !(this.duration > 0) || !Number.isFinite(seconds)) return;
		const to = Math.min(this.duration, Math.max(0, seconds));
		if (this.part && (to < this.part.from || to > this.part.to)) {
			this.part = null;
			this.#tune();
		}
		this.#jump(to);
	}

	/**
	 * Pauses and goes a frame back or on.
	 *
	 * @param by - Which way.
	 * @param frame - How long a frame lasts, in seconds.
	 */
	step(by: -1 | 1, frame: number) {
		this.pause();
		// NOTE: the middle of the frame: its exact start may still show the one before
		this.seek((Math.floor(this.position / frame + 1e-3) + by + 0.5) * frame);
	}

	/** Loops the whole file, or nothing. */
	setLoop(on: boolean) {
		this.loop = on;
		this.part = null;
		this.#tune();
	}

	/** Loops a part of the file; the playback moves into it. */
	setPart(part: Part) {
		this.loop = true;
		this.part = part;
		this.#tune();
		if (this.position < part.from || this.position > part.to) this.#jump(part.from);
	}

	/** Sets the page's speed, for this track and every other. */
	setRate(rate: number) {
		page.rate = rate;
		this.#tuneAll();
	}

	/** Sets the device's volume, 0 to 1, for every track; 0 turns the sound
	 * off and keeps the volume for when it is back on. */
	setVolume(volume: number) {
		const to = Math.min(1, Math.max(0, volume));
		page.muted = to === 0;
		if (to > 0) prefs.setVolume(to);
		this.#tuneAll();
	}

	/** Turns the page's sound off or on. */
	toggleMuted() {
		page.muted = !page.muted;
		this.#tuneAll();
	}

	/** Stops it and lets the element and its connection go. */
	destroy() {
		this.#leave();
		this.#halt();
		for (const off of this.#off) off();
		this.#off = [];
		const media = this.#media;
		this.#media = null;
		this.#opened = this.#wants = false;
		this.playing = this.waiting = false;
		if (media) {
			media.pause();
			media.removeAttribute('src');
			media.load();
		}
		if (sounding === this.#handle) {
			sounding = null;
			silence();
		}
	}

	/** Keeps where it is for the next time the recording is shown. */
	#leave() {
		if (!this.#key || !this.duration) return;
		if (this.position > 0 && this.position < this.duration - END_S)
			places.set(this.#key, this.position);
		else places.delete(this.#key);
	}

	#jump(to: number) {
		if (!this.#media) return;
		this.#media.currentTime = to;
		this.position = to;
	}

	#tune() {
		const media = this.#media;
		if (!media) return;
		media.playbackRate = page.rate;
		media.muted = page.muted;
		media.volume = prefs.volume;
		media.loop = this.loop && !this.part;
	}

	#tuneAll() {
		sounding?.tune();
		this.#tune();
	}

	/** Back to the start of the part once its end is reached. */
	#round() {
		const [media, part] = [this.#media, this.part];
		if (media && part && !media.paused && !media.seeking && media.currentTime >= part.to)
			this.#jump(part.from);
	}

	/** The element with its link; null while a video's is not on the page yet. */
	#open(): HTMLMediaElement | null {
		if (!this.#media && this.kind === 'audio') this.#wire(new Audio());
		const media = this.#media;
		if (!media) {
			this.#early = true;
			return null;
		}
		if (!this.#opened && this.#src) {
			this.#opened = true;
			media.src = this.#src;
		}
		return media;
	}

	#wire(audio: HTMLMediaElement) {
		audio.preload = 'metadata';
		this.#media = audio;
		this.#tune();
		const on = (type: keyof HTMLMediaElementEventMap, run: () => void) => {
			audio.addEventListener(type, run);
			this.#off.push(() => audio.removeEventListener(type, run));
		};
		const length = () => {
			if (Number.isFinite(audio.duration) && audio.duration > 0) this.duration = audio.duration;
		};
		const sync = () => {
			if (this.#resume === null) this.position = audio.currentTime;
		};
		const have = () => {
			const { buffered } = audio;
			this.buffered = Array.from({ length: buffered.length }, (_, i) => ({
				from: buffered.start(i),
				to: buffered.end(i)
			}));
		};
		on('progress', have);
		on('loadedmetadata', () => {
			length();
			if (this.#resume !== null) {
				audio.currentTime = Math.min(this.#resume, this.duration || this.#resume);
				this.#resume = null;
			}
			this.#picture();
		});
		on('durationchange', length);
		on('play', () => {
			this.playing = true;
			announce(this);
		});
		on('playing', () => {
			this.waiting = false;
			this.#run();
		});
		on('waiting', () => (this.waiting = true));
		on('pause', () => {
			this.#halt();
			this.playing = this.waiting = false;
			sync();
		});
		on('ended', () => {
			// NOTE: a part that reaches the file's end ends with it
			if (this.part) {
				this.#jump(this.part.from);
				audio.play().catch(() => {});
				return;
			}
			this.#halt();
			this.#wants = this.playing = this.waiting = false;
			length();
			this.position = this.duration || audio.currentTime;
		});
		on('seeked', () => {
			sync();
			have();
		});
		on('timeupdate', () => {
			// NOTE: a tab in the background gets no frames, and its part loops too
			this.#round();
			if (!this.#frame) sync();
		});
		on('error', () => void this.#fail(audio));
	}

	/** The newest link, from where the playback was. */
	#reload() {
		const audio = this.#media;
		if (!audio) return;
		this.#resume = this.position;
		audio.src = this.#src;
	}

	/** The element gave up: a newer link is tried quietly first, then the hub
	 * is asked about the link that failed, to say why. */
	async #fail(audio: HTMLMediaElement) {
		const code = audio.error?.code;
		if (!code || code === MediaError.MEDIA_ERR_ABORTED) return;
		this.#halt();
		this.waiting = false;
		const [used, key] = [audio.currentSrc || audio.src, this.#key];
		// NOTE: links run out after six hours; the page may hold a newer one by now
		if (code !== MediaError.MEDIA_ERR_DECODE && this.#src && absolute(this.#src) !== used) {
			this.#reload();
			if (this.#wants) audio.play().catch(() => {});
			return;
		}
		this.playing = false;
		this.#resume = null;
		let status: number | null = null;
		if (code !== MediaError.MEDIA_ERR_DECODE) {
			try {
				status = (await fetch(used, { method: 'HEAD', cache: 'no-store' })).status;
			} catch {
				// NOTE: no answer is the answer
			}
		}
		if (this.#media === audio && this.#key === key) this.problem = problemOf(code, status);
	}

	/** NOTE: decided once the element has read the recording's length: decoding takes memory by the minute. */
	#picture() {
		const [audio, key] = [this.#media, this.#key];
		if (!this.#wanted || !audio || !key || this.wave) return;
		if (audio.readyState < HTMLMediaElement.HAVE_METADATA) return;
		if (!waveFits(this.#bytes, audio.duration)) return;
		void waveOf(key, this.#src).then((made) => {
			if (!made || key !== this.#key) return;
			this.wave = made.peaks;
			// NOTE: a recording made in a browser often says no length until played through
			if (!this.duration && made.seconds > 0) this.duration = made.seconds;
		});
	}

	/** The playhead runs with the frames while it plays, not with `timeupdate`'s four steps a second. */
	#run() {
		cancelAnimationFrame(this.#frame);
		const step = () => {
			this.#round();
			if (this.#media && this.#resume === null) this.position = this.#media.currentTime;
			this.#frame = requestAnimationFrame(step);
		};
		this.#frame = requestAnimationFrame(step);
	}

	#halt() {
		cancelAnimationFrame(this.#frame);
		this.#frame = 0;
	}
}
