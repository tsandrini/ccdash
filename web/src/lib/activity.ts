// When the thin line at the top of the page shows that something is being
// waited for: not for a quick round trip, and once up long enough to be
// read, through the short gaps between requests that follow each other. The
// thresholds alone, so the tests read them; the state is in
// `activity.svelte.ts`.

/** Waiting shorter than this never shows. */
export const SHOW_AFTER_MS = 300;
/** Once shown it stays at least this long. */
export const MIN_VISIBLE_MS = 500;
/** After the last request ends, how long to wait for a follow-up before hiding. */
export const LINGER_MS = 150;

/** What an answer takes to be on the page, about. */
export const SETTLE_MS = 30;

export class Activity {
	/** Waits going on. */
	#pending = 0;
	/** Told once nothing is waited for. */
	#resting: (() => void)[] = [];
	#visible = false;
	#shownAt = 0;
	#showing: ReturnType<typeof setTimeout> | undefined;
	#hiding: ReturnType<typeof setTimeout> | undefined;
	readonly #show: (visible: boolean) => void;

	/** @param show - Told each time the line is to appear or to go. */
	constructor(show: (visible: boolean) => void) {
		this.#show = show;
	}

	/**
	 * Begins a wait.
	 *
	 * @returns What ends it; a second call does nothing.
	 */
	begin(): () => void {
		if (++this.#pending === 1) this.#busy();
		let ended = false;
		return () => {
			if (ended) return;
			ended = true;
			if (--this.#pending === 0) this.#idle();
		};
	}

	/** Resolves once nothing is waited for: at once when nothing is, else
	 * `SETTLE_MS` after the last of it. */
	async rest(): Promise<void> {
		while (this.#pending > 0) {
			await new Promise<void>((done) => this.#resting.push(done));
			// NOTE: the answer is read and drawn, or asks for more, in the meantime
			await new Promise((next) => setTimeout(next, SETTLE_MS));
		}
	}

	/** Waits for `work`, whichever way it ends. */
	async track<T>(work: Promise<T>): Promise<T> {
		const end = this.begin();
		try {
			return await work;
		} finally {
			end();
		}
	}

	#busy(): void {
		clearTimeout(this.#hiding);
		if (this.#visible) return;
		this.#showing = setTimeout(() => {
			this.#shownAt = Date.now();
			this.#set(true);
		}, SHOW_AFTER_MS);
	}

	#idle(): void {
		for (const done of this.#resting.splice(0)) done();
		clearTimeout(this.#showing);
		if (!this.#visible) return;
		const left = this.#shownAt + MIN_VISIBLE_MS - Date.now();
		this.#hiding = setTimeout(() => this.#set(false), Math.max(LINGER_MS, left));
	}

	#set(visible: boolean): void {
		this.#visible = visible;
		this.#show(visible);
	}
}
