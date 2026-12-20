// A recording to play: the element that sounds, where the playback is, how
// long the recording is, why it does not play, and the picture of its
// sound. A component makes one per recording it shows and destroys it with
// itself; `components/audio/AudioPlayer.svelte` and `AudioButton.svelte`
// are built on it. Nothing is asked of the hub until the recording is on
// the screen (`load`, `want`). The bytes stream from the link as they
// play, so a long recording starts at once; the picture is made of a small
// one only, fetched whole once for the page's life. One track sounds at a
// time on a page, and the speed is the page's, the same for every track.

import { PEAKS, peaks, problemOf, waveFits, type Problem } from './player';

/** The track that sounds, or sounded last. */
let sounding: { pause: () => void; rate: (rate: number) => void } | null = null;
/** The page's speed: every track plays at it. */
const speed = $state({ rate: 1 });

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

/** One recording a page may play. */
export class Track {
	/** It was started and not paused (it may be waiting for data). */
	playing = $state(false);
	/** Playing, but waiting for the bytes to go on. */
	waiting = $state(false);
	/** Where the playback is, in seconds. */
	position = $state(0);
	/** The recording's length in seconds; 0 while not known. */
	duration = $state(0);
	/** Why it does not play; the next `play` tries again. */
	problem = $state<Problem | null>(null);
	/** Its sound as values from 0 to 1 along its length, once made. */
	wave = $state.raw<number[] | null>(null);
	/** Its name, for the lock screen. */
	name = '';

	#audio: HTMLAudioElement | null = null;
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
	readonly #handle = {
		pause: () => this.pause(),
		rate: (rate: number) => {
			if (this.#audio) this.#audio.playbackRate = rate;
		}
	};

	/** The page's speed (1 is as recorded). */
	get rate(): number {
		return speed.rate;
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
			// NOTE: a picture whose fetch failed is tried again with the newer link
			this.#picture();
			return;
		}
		this.#key = key;
		this.#halt();
		this.#wants = false;
		this.#resume = null;
		this.playing = this.waiting = false;
		this.position = this.duration = 0;
		this.problem = null;
		this.wave = null;
		if (this.#audio) {
			this.#audio.pause();
			this.#audio.src = src;
		}
	}

	/** The recording is on the screen: its length is read now. */
	load() {
		this.#element();
	}

	/** As `load`, and its picture is made too, when it gets one. */
	want() {
		this.#wanted = true;
		this.#element();
		this.#picture();
	}

	play() {
		const audio = this.#element();
		this.#wants = true;
		if (this.problem || audio.error) {
			this.problem = null;
			this.#reload();
		}
		if (sounding !== this.#handle) sounding?.pause();
		sounding = this.#handle;
		audio.playbackRate = speed.rate;
		audio.play().catch((e: unknown) => {
			// NOTE: a pause ends a play that was starting; a failed source is the error event's
			if (e instanceof DOMException && e.name === 'NotAllowedError') this.playing = false;
		});
	}

	pause() {
		this.#wants = false;
		this.#audio?.pause();
	}

	toggle() {
		if (this.playing) this.pause();
		else this.play();
	}

	/** Moves the playback to `seconds`, held within the recording. */
	seek(seconds: number) {
		const audio = this.#audio;
		if (!audio || !(this.duration > 0) || !Number.isFinite(seconds)) return;
		const to = Math.min(this.duration, Math.max(0, seconds));
		audio.currentTime = to;
		this.position = to;
	}

	/** Sets the page's speed, for this track and every other. */
	setRate(rate: number) {
		speed.rate = rate;
		sounding?.rate(rate);
		this.#handle.rate(rate);
	}

	/** Stops it and lets the element and its connection go. */
	destroy() {
		this.#halt();
		for (const off of this.#off) off();
		this.#off = [];
		const audio = this.#audio;
		this.#audio = null;
		if (audio) {
			audio.pause();
			audio.removeAttribute('src');
			audio.load();
		}
		if (sounding === this.#handle) {
			sounding = null;
			silence();
		}
	}

	#element(): HTMLAudioElement {
		if (this.#audio) return this.#audio;
		const audio = new Audio();
		audio.preload = 'metadata';
		this.#audio = audio;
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
			this.#halt();
			this.#wants = this.playing = this.waiting = false;
			length();
			this.position = this.duration || audio.currentTime;
		});
		on('seeked', sync);
		on('timeupdate', () => {
			if (!this.#frame) sync();
		});
		on('error', () => void this.#fail(audio));
		if (this.#src) audio.src = this.#src;
		return audio;
	}

	/** The newest link, from where the playback was. */
	#reload() {
		const audio = this.#audio;
		if (!audio) return;
		this.#resume = this.position;
		audio.src = this.#src;
	}

	/** The element gave up: a newer link is tried quietly first, then the hub
	 * is asked about the link that failed, to say why. */
	async #fail(audio: HTMLAudioElement) {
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
		if (this.#audio === audio && this.#key === key) this.problem = problemOf(code, status);
	}

	/** NOTE: decided once the element has read the recording's length: decoding takes memory by the minute. */
	#picture() {
		const [audio, key] = [this.#audio, this.#key];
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
			if (this.#audio && this.#resume === null) this.position = this.#audio.currentTime;
			this.#frame = requestAnimationFrame(step);
		};
		this.#frame = requestAnimationFrame(step);
	}

	#halt() {
		cancelAnimationFrame(this.#frame);
		this.#frame = 0;
	}
}
