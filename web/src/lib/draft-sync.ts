// One draft in three places: the field, this device's copy and the hub.
// Beside its copy the device keeps what the hub had when the two last
// agreed (`Kept.hub`). That tells a text typed here since, which goes up,
// from one the hub has let go of (sent or emptied on another device),
// which goes from here as well instead of coming back as new.

/** This device's copy of a draft. */
export interface Kept {
	text: string;
	/** What the hub had when the two last agreed; null when that was never
	 * noted (a copy kept before it was). */
	hub: string | null;
}

/** What the hub says of a draft. */
export interface Told {
	text: string;
	/** Set while an editor on a machine has it. */
	editing: unknown;
}

/** What the drafts are kept with. */
export interface Ways {
	/** Whether the hub's drafts are known and it can be written to. */
	ready(): boolean;
	/** Whether this token keeps the draft on the hub, not on the device alone. */
	onHub(key: string): boolean;
	/** The hub's draft as last heard; nothing when it has none. */
	told(key: string): Told | undefined;
	read(key: string): Kept;
	keep(key: string, kept: Kept): void;
	/**
	 * Writes the draft on the hub; an empty text drops it.
	 *
	 * @returns The text the hub has now.
	 * @throws When the hub did not take it.
	 */
	put(key: string, text: string): Promise<string>;
}

/** The drafts of this panel, by key. */
export class Drafts {
	#ways: Ways;
	#pause: number;
	/** What each field has, as it opened or as it said last. */
	#text = new Map<string, string>();
	/** What the hub had when it and this device last agreed. */
	#hub = new Map<string, string>();
	#pending = new Map<string, string>();
	#timers = new Map<string, ReturnType<typeof setTimeout>>();
	/** Writes on their way, one after another. */
	#writes = new Map<string, Promise<void>>();

	/**
	 * @param ways - Where the drafts are kept.
	 * @param pause - How long after the last keystroke the hub gets one, in ms.
	 */
	constructor(ways: Ways, pause: number) {
		this.#ways = ways;
		this.#pause = pause;
	}

	/** The text a field starts with: the hub's, or what was typed here since
	 * the two last agreed; this device's copy until the hub is heard. */
	open(key: string): string {
		const { text, hub } = this.#ways.read(key);
		this.#text.set(key, text);
		if (!this.#hub.has(key)) this.#hub.set(key, hub ?? text);
		return this.heard(key) ?? text;
	}

	/** The field has `text`: kept here at once, on the hub after the pause. */
	note(key: string, text: string) {
		if (text === (this.#text.get(key) ?? '')) return;
		this.#text.set(key, text);
		this.#keep(key);
		if (!this.#ways.onHub(key)) return;
		if (text === (this.#hub.get(key) ?? '') && !this.#writes.has(key)) this.#drop(key);
		else this.#later(key, text);
	}

	/**
	 * What the hub says now, against the field.
	 *
	 * @returns The text the field takes, or null when it keeps its own: the
	 *   hub says nothing new, or it was typed in since (its text goes up next).
	 */
	heard(key: string): string | null {
		const ready = this.#ways.ready();
		const told = this.#ways.told(key);
		const onHub = this.#ways.onHub(key);
		if (!ready || told?.editing || (!told && !onHub)) return null;
		const waits = this.#pending.get(key);
		if (waits !== undefined) {
			if (!this.#timers.has(key)) this.#later(key, waits);
			return null;
		}
		if (this.#writes.has(key)) return null;
		const hub = told?.text ?? '';
		const text = this.#text.get(key) ?? '';
		const typed = text !== (this.#hub.get(key) ?? '');
		// NOTE: what was typed here is never lost to a draft that is gone
		if (typed && text !== hub && (!onHub || !hub || hub === this.#hub.get(key))) {
			if (onHub) this.#later(key, text);
			return null;
		}
		this.agreed(key, hub);
		return hub === text ? null : hub;
	}

	/** Sends what waits for the hub now. */
	async flush(key: string): Promise<void> {
		this.#stop(key);
		const text = this.#pending.get(key);
		if (text !== undefined && this.#ways.ready()) {
			this.#pending.delete(key);
			if (this.#ways.onHub(key) && !this.#ways.told(key)?.editing) this.#write(key, text);
		}
		await this.#writes.get(key);
	}

	/** Nothing is left of the draft anywhere: it was sent. */
	clear(key: string) {
		this.#drop(key);
		this.#text.set(key, '');
		this.#keep(key);
		if (!this.#ways.onHub(key)) return;
		if (this.#hub.get(key) || this.#writes.has(key)) this.#write(key, '');
	}

	/** The field and the hub both have `text`. */
	agreed(key: string, text: string) {
		this.#drop(key);
		this.#text.set(key, text);
		this.#hub.set(key, text);
		this.#keep(key);
	}

	#keep(key: string) {
		this.#ways.keep(key, { text: this.#text.get(key) ?? '', hub: this.#hub.get(key) ?? '' });
	}

	#stop(key: string) {
		clearTimeout(this.#timers.get(key));
		this.#timers.delete(key);
	}

	#drop(key: string) {
		this.#stop(key);
		this.#pending.delete(key);
	}

	#later(key: string, text: string) {
		this.#stop(key);
		this.#pending.set(key, text);
		this.#timers.set(
			key,
			setTimeout(() => void this.flush(key), this.#pause)
		);
	}

	#write(key: string, text: string) {
		const write = (this.#writes.get(key) ?? Promise.resolve())
			.then(() => this.#ways.put(key, text))
			.then(
				(now) => {
					this.#hub.set(key, now);
					this.#keep(key);
				},
				() => {
					// NOTE: the local copy stands; it goes up once the hub is back. Not one an
					// editor was opened on meanwhile: the hub has it, and what the editor saves wins
					const owed = this.#text.get(key) === text && this.#hub.get(key) !== text;
					if (owed && !this.#pending.has(key)) this.#pending.set(key, text);
				}
			)
			.finally(() => {
				if (this.#writes.get(key) === write) this.#writes.delete(key);
			});
		this.#writes.set(key, write);
	}
}
