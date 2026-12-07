// The shared settings: what is the same from every device, kept on the
// hub (`src/settings.rs`). Their definitions (key, kind, default, the
// words for them) are built into the panel from the hub's own list
// (`api/settings.json`, written by `cargo test api`), so a setting has its
// default before the hub answers; the values are read at the start, read
// again when the hub says one changed, and kept on the device for the
// first paint and for when the hub is away.
//
// What a device kept for itself before the settings were shared (quick
// replies, templates, the vimrc, the composer's look, the photo size) is
// taken over once: the first device to come gives its own where the hub
// has none; a later device whose own differ keeps them aside
// (`differing`) until its owner picks.

import { browser } from '$app/env';
import generated from './api/settings.json' with { type: 'json' };
import { Unauthorized } from './api/client';
import { fetchSettings, putSetting, resetSetting } from './api/index';
import type { SettingDefinition, SettingHeld } from './api/types';

/** Every shared setting's definition, in the hub's order. */
export const DEFINITIONS = (generated as unknown as { definitions: SettingDefinition[] })
	.definitions;
const BY_KEY: Record<string, SettingDefinition> = Object.fromEntries(
	DEFINITIONS.map((def) => [def.key, def])
);

/** The definition of a shared setting. Throws for a key that is none: a mistake in the code. */
export function definitionOf(key: string): SettingDefinition {
	const def = BY_KEY[key];
	if (!def) throw new Error(`no shared setting ${key}`);
	return def;
}

/** What the hub last answered, kept on the device. */
const CACHE_KEY = 'ccdash.shared';
/** This device's own values were looked at once. */
const TAKEN_KEY = 'ccdash.shared.taken';
/** Its own values that differ from the shared ones, until its owner picks. */
const DIFFERING_KEY = 'ccdash.shared.differing';

function stored<T>(key: string): T | undefined {
	if (!browser) return undefined;
	try {
		const raw = localStorage.getItem(key);
		return raw === null ? undefined : (JSON.parse(raw) as T);
	} catch {
		return undefined;
	}
}

const text = (key: string) => (browser ? (localStorage.getItem(key) ?? undefined) : undefined);
const part = (key: string, field: string) => stored<Record<string, unknown>>(key)?.[field];

/** Where a device kept each of these settings for itself, before they
 * were shared. */
const OWN: Record<string, () => unknown> = {
	'composer.vim': () => {
		const mode = text('ccdash.vim');
		// NOTE: "on" at a desk meant "on here": shared, that is auto, which leaves a phone alone
		const fine = browser && !matchMedia('(pointer: coarse)').matches;
		return mode === 'on' && fine ? 'auto' : mode;
	},
	'composer.vimrc': () => text('ccdash.vimrc'),
	'composer.numbers': () => part('ccdash.editor', 'numbers'),
	'composer.markdown': () => part('ccdash.editor', 'markdown'),
	'composer.wrap': () => part('ccdash.editor', 'wrap'),
	'composer.clipboard': () => part('ccdash.editor', 'clipboard'),
	'composer.paste': () => part('ccdash.editor', 'paste'),
	'composer.hop': () => part('ccdash.editor', 'hop'),
	'composer.hop_keys': () => part('ccdash.editor', 'hopKeys'),
	'composer.quick_replies': () => stored('ccdash.quick'),
	'composer.templates': () => stored('ccdash.templates'),
	'attachments.resize': () => part('ccdash.attachprefs', 'resize'),
	'attachments.edge': () => part('ccdash.attachprefs', 'edge')
};

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

class Shared {
	/** What the hub holds, by key: until its first answer, what it answered
	 * last on this device. */
	#held = $state<Record<string, SettingHeld>>(stored(CACHE_KEY) ?? {});
	/** The hub answered since the page loaded. */
	loaded = $state(false);
	/** Why the last write of a setting was refused, by key. */
	errors = $state<Record<string, string>>({});
	/** The hub refused this device's token. */
	unauthorized = $state(false);
	/** This device's own values that differ from the shared ones, by key. */
	differing = $state<Record<string, unknown>>(stored(DIFFERING_KEY) ?? {});
	#reading = false;
	#again = false;

	/**
	 * A setting's value: the hub's, and before a device ever heard from
	 * the hub its own old one, else the default.
	 */
	get<T>(key: string): T {
		const held = this.#held[key];
		if (held) return held.value as T;
		const own = OWN[key]?.();
		return (own === undefined ? definitionOf(key).default : own) as T;
	}

	/** Whether the setting is set (false: its default is in effect). */
	isSet(key: string): boolean {
		return Boolean(this.#held[key]?.from);
	}

	/** Who set it and when, for a tooltip; nothing for a default. */
	setBy(key: string): { at: number; by: string | null } | null {
		const held = this.#held[key];
		return held?.updated_at ? { at: held.updated_at, by: held.updated_by } : null;
	}

	#keep() {
		if (browser) localStorage.setItem(CACHE_KEY, JSON.stringify(this.#held));
	}

	#failed(key: string, e: unknown) {
		if (e instanceof Unauthorized) this.unauthorized = true;
		// NOTE: fetch rejects with a TypeError when the hub cannot be reached at all
		else if (e instanceof TypeError) this.errors[key] = 'The hub did not answer: nothing changed.';
		else this.errors[key] = e instanceof Error ? e.message : String(e);
	}

	/**
	 * Sets a setting for every device. It shows at once and goes back when
	 * the hub refuses it; why is in `errors`.
	 *
	 * @returns Whether the hub took it.
	 */
	async set(key: string, value: unknown): Promise<boolean> {
		const before = this.#held[key];
		this.#held[key] = { value, from: 'everywhere', updated_at: Date.now(), updated_by: null };
		delete this.errors[key];
		try {
			this.#held[key] = await putSetting(key, value);
			this.#keep();
			return true;
		} catch (e) {
			if (before) this.#held[key] = before;
			else delete this.#held[key];
			this.#failed(key, e);
			return false;
		}
	}

	/** Puts a setting back to its default, for every device. */
	async reset(key: string): Promise<boolean> {
		delete this.errors[key];
		try {
			this.#held[key] = await resetSetting(key);
			this.#keep();
			return true;
		} catch (e) {
			this.#failed(key, e);
			return false;
		}
	}

	/** Reads every setting from the hub; a call during a reading reads once more after it. */
	async load(): Promise<void> {
		if (this.#reading) {
			this.#again = true;
			return;
		}
		this.#reading = true;
		try {
			this.#held = (await fetchSettings()).values;
			this.#keep();
			const first = !this.loaded;
			this.loaded = true;
			if (first) this.#takeOver();
		} catch (e) {
			// NOTE: away or refused: what the device kept stays in use
			if (e instanceof Unauthorized) this.unauthorized = true;
		} finally {
			this.#reading = false;
			if (this.#again) {
				this.#again = false;
				void this.load();
			}
		}
	}

	/** Once per device: gives its own values where the hub has none, and
	 * keeps aside the ones that differ from what the hub has. */
	#takeOver() {
		if (!browser || localStorage.getItem(TAKEN_KEY)) return;
		const differing: Record<string, unknown> = {};
		for (const [key, read] of Object.entries(OWN)) {
			const own = read();
			const held = this.#held[key];
			if (own === undefined || !held || same(own, held.value)) continue;
			if (held.from === null) void this.set(key, own);
			else differing[key] = own;
		}
		localStorage.setItem(TAKEN_KEY, '1');
		this.#settle(differing);
	}

	#settle(differing: Record<string, unknown>) {
		this.differing = differing;
		if (!browser) return;
		if (Object.keys(differing).length)
			localStorage.setItem(DIFFERING_KEY, JSON.stringify(differing));
		else localStorage.removeItem(DIFFERING_KEY);
	}

	/** This device's own values become the shared ones. */
	async useOwn(): Promise<void> {
		const left: Record<string, unknown> = {};
		for (const [key, own] of Object.entries(this.differing))
			if (!(await this.set(key, own))) left[key] = own;
		this.#settle(left);
	}

	/** The shared ones stay; this device's own are let go. */
	keepShared() {
		this.#settle({});
	}
}

export const shared = new Shared();
