// The shared settings: what is the same from every device, kept on the
// hub (`crates/data/src/settings.rs`). Their definitions (key, kind,
// default, the words for them) are built into the panel from the hub's own
// list (`api/settings.json`, written by `cargo test api`), so a setting has
// its default before the hub answers; the values are read at the start,
// read again when the hub says one changed, and kept on the device for the
// first paint and for when the hub is away.
//
// What a device kept for itself before a setting was shared (quick
// replies, templates, the vimrc, the composer's look, the photo size, the
// graph's display) is taken over once per setting: the first device to
// come gives its own where the hub has none; a later device whose own
// differ keeps them aside (`differing`) until its owner picks. After that
// the device's old copy is dropped.

import { browser } from '$app/env';
import generated from './api/settings.json' with { type: 'json' };
import { access } from './access.svelte';
import { Unauthorized } from './api/client';
import { fetchSettings, putSetting, resetSetting } from './api/index';
import type { SettingDefinition, SettingHeld, SettingLower, SettingScope } from './api/types';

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
/** The settings whose old value on this device was looked at: a list of
 * keys. NOTE: the first version wrote `1`, for the ones in `FIRST`. */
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

/** Where a device kept a setting for itself before it was shared: the
 * browser's key (`from`), and its value as the shared setting takes it. */
const OWN: Record<string, { from: string; read: () => unknown }> = {
	'composer.vim': {
		from: 'ccdash.vim',
		read: () => {
			const mode = text('ccdash.vim');
			// NOTE: "on" at a desk meant "on here": shared, that is auto, which leaves a phone alone
			const fine = browser && !matchMedia('(pointer: coarse)').matches;
			return mode === 'on' && fine ? 'auto' : mode;
		}
	},
	'composer.vimrc': { from: 'ccdash.vimrc', read: () => text('ccdash.vimrc') },
	'composer.numbers': { from: 'ccdash.editor', read: () => part('ccdash.editor', 'numbers') },
	'composer.markdown': { from: 'ccdash.editor', read: () => part('ccdash.editor', 'markdown') },
	'composer.wrap': { from: 'ccdash.editor', read: () => part('ccdash.editor', 'wrap') },
	'composer.clipboard': { from: 'ccdash.editor', read: () => part('ccdash.editor', 'clipboard') },
	'composer.paste': { from: 'ccdash.editor', read: () => part('ccdash.editor', 'paste') },
	'composer.hop': { from: 'ccdash.editor', read: () => part('ccdash.editor', 'hop') },
	'composer.hop_keys': { from: 'ccdash.editor', read: () => part('ccdash.editor', 'hopKeys') },
	'composer.quick_replies': { from: 'ccdash.quick', read: () => stored('ccdash.quick') },
	'composer.templates': { from: 'ccdash.templates', read: () => stored('ccdash.templates') },
	'attachments.resize': {
		from: 'ccdash.attachprefs',
		read: () => part('ccdash.attachprefs', 'resize')
	},
	'attachments.edge': {
		from: 'ccdash.attachprefs',
		read: () => part('ccdash.attachprefs', 'edge')
	},
	'appearance.grid': {
		from: 'ccdash.grid',
		read: () => {
			const grid = text('ccdash.grid');
			return grid === undefined ? undefined : grid === 'on';
		}
	},
	'graph.view': { from: 'ccdash.graph', read: () => part('ccdash.graph', 'view') },
	'graph.colour': { from: 'ccdash.graph', read: () => part('ccdash.graph', 'colour') },
	'graph.size': { from: 'ccdash.graph', read: () => part('ccdash.graph', 'size') },
	'graph.layout': { from: 'ccdash.graph', read: () => part('ccdash.graph', 'layout') },
	'graph.physics': { from: 'ccdash.graph', read: () => part('ccdash.graph', 'physics') }
};
/** The settings the first version of the take-over knew. */
const FIRST = Object.keys(OWN).filter(
	(key) => key.startsWith('composer.') || key.startsWith('attachments.')
);

/** The settings whose old value on this device was looked at already. */
function taken(): Set<string> {
	const raw = browser ? localStorage.getItem(TAKEN_KEY) : null;
	if (raw === null) return new Set();
	if (raw === '1') return new Set(FIRST);
	try {
		return new Set(JSON.parse(raw) as string[]);
	} catch {
		return new Set(FIRST);
	}
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/**
 * A place shared settings are read and set at: everywhere (`shared`), or a
 * workspace or a project of one (`SettingsOfPlace`). A setting's value at
 * a place is the place's own when it has one, else the one of the place
 * above, else the default.
 */
export interface SettingsPlace {
	readonly scope: SettingScope;
	/** Why the last write of a setting was refused, by key. */
	readonly errors: Record<string, string>;
	/** The value in effect at this place. */
	get<T>(key: string): T;
	/** Whether this place has a value of its own for the setting. */
	isSet(key: string): boolean;
	/** Where the value in effect here is set; null when it is the default. */
	from(key: string): SettingScope | null;
	/** The narrower places inside this one that have a value of their own. */
	lower(key: string): SettingLower[];
	/** Sets the setting at this place. Resolves to whether the hub took it;
	 * a token without `settings:write` is told why not, and nothing is sent. */
	set(key: string, value: unknown): Promise<boolean>;
	/** Takes this place's own value away. */
	reset(key: string): Promise<boolean>;
}

/** Why a write did not go through, in words for the row; null when the token was refused. */
function whyNot(e: unknown): string | null {
	if (e instanceof Unauthorized) return null;
	// NOTE: fetch rejects with a TypeError when the hub cannot be reached at all
	if (e instanceof TypeError) return 'The hub did not answer: nothing changed.';
	return e instanceof Error ? e.message : String(e);
}

/** Why this token writes no shared setting, kept as the row's error; nothing when it may. */
function readOnly(errors: Record<string, string>, key: string): boolean {
	const why = access.why('settings:write');
	if (why === undefined) return false;
	errors[key] = why;
	return true;
}

class Shared implements SettingsPlace {
	readonly scope = 'everywhere' as const;
	/** Where a workspace or a project has its own value, by key. */
	#lower = $state<Record<string, SettingLower[]>>({});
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
	/** Changes waiting to be sent (`setSoon`), by key: the timer, and the
	 * value before the first of them. */
	#soon = new Map<
		string,
		{ timer: ReturnType<typeof setTimeout>; before: SettingHeld | undefined }
	>();

	/**
	 * A setting's value: the hub's, and before a device ever heard from
	 * the hub its own old one, else the default.
	 */
	get<T>(key: string): T {
		const held = this.#held[key];
		if (held) return held.value as T;
		const own = OWN[key]?.read();
		return (own === undefined ? definitionOf(key).default : own) as T;
	}

	/** Whether the setting is set (false: its default is in effect). */
	isSet(key: string): boolean {
		return Boolean(this.#held[key]?.from);
	}

	from(key: string): SettingScope | null {
		return this.#held[key]?.from ?? null;
	}

	lower(key: string): SettingLower[] {
		return this.#lower[key] ?? [];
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
		const why = whyNot(e);
		if (why === null) this.unauthorized = true;
		else this.errors[key] = why;
	}

	/**
	 * Sets a setting for every device. It shows at once and goes back when
	 * the hub refuses it; why is in `errors`.
	 *
	 * @returns Whether the hub took it.
	 */
	async set(key: string, value: unknown): Promise<boolean> {
		if (readOnly(this.errors, key)) return false;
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

	/**
	 * Sets a setting that changes many times in a moment (a slider): it
	 * shows at once, and the hub is told once it has been still for `ms`.
	 */
	setSoon(key: string, value: unknown, ms = 400) {
		if (readOnly(this.errors, key)) return;
		const waiting = this.#soon.get(key);
		clearTimeout(waiting?.timer);
		const before = waiting ? waiting.before : this.#held[key];
		this.#held[key] = { value, from: 'everywhere', updated_at: Date.now(), updated_by: null };
		delete this.errors[key];
		const timer = setTimeout(async () => {
			this.#soon.delete(key);
			try {
				this.#held[key] = await putSetting(key, value);
				this.#keep();
			} catch (e) {
				if (before) this.#held[key] = before;
				else delete this.#held[key];
				this.#failed(key, e);
			}
		}, ms);
		this.#soon.set(key, { timer, before });
	}

	/** Puts a setting back to its default, for every device. */
	async reset(key: string): Promise<boolean> {
		if (readOnly(this.errors, key)) return false;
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
		// NOTE: a token that reads no settings has what the device kept, else the defaults
		if (!access.can('settings:read')) return;
		if (this.#reading) {
			this.#again = true;
			return;
		}
		this.#reading = true;
		try {
			const { values, lower } = await fetchSettings();
			// NOTE: what waits to be sent is newer than what the hub answers
			for (const key of this.#soon.keys()) if (this.#held[key]) values[key] = this.#held[key];
			this.#held = values;
			this.#lower = lower ?? {};
			this.#keep();
			const first = !this.loaded;
			this.loaded = true;
			// NOTE: giving a device's own values to the hub is a write
			if (first && access.can('settings:write')) this.#takeOver();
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

	/** Once per device and setting: gives its own value where the hub has
	 * none, and keeps aside the one that differs from what the hub has. */
	#takeOver() {
		if (!browser) return;
		const done = taken();
		const differing = { ...this.differing };
		for (const [key, own] of Object.entries(OWN)) {
			if (done.has(key)) continue;
			done.add(key);
			const mine = own.read();
			const held = this.#held[key];
			if (mine === undefined || !held || same(mine, held.value)) continue;
			if (held.from === null) void this.set(key, mine);
			else differing[key] = mine;
		}
		localStorage.setItem(TAKEN_KEY, JSON.stringify([...done]));
		this.#settle(differing);
	}

	#settle(differing: Record<string, unknown>) {
		this.differing = differing;
		if (!browser) return;
		if (Object.keys(differing).length)
			localStorage.setItem(DIFFERING_KEY, JSON.stringify(differing));
		else localStorage.removeItem(DIFFERING_KEY);
		// The device's old copies go, but for the ones its owner has yet to pick about.
		const waiting = new Set(Object.keys(differing).map((key) => OWN[key]?.from));
		for (const { from } of Object.values(OWN))
			if (!waiting.has(from)) localStorage.removeItem(from);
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

/**
 * The shared settings as a workspace, or a project of one, has them: what
 * is about the sessions working there. Read when its page opens and when
 * the hub says a setting changed; until the hub answers, what everywhere
 * has is shown.
 */
export class SettingsOfPlace implements SettingsPlace {
	readonly scope: SettingScope;
	readonly workspace: string;
	readonly project: string | null;
	#held = $state<Record<string, SettingHeld>>({});
	#lower = $state<Record<string, SettingLower[]>>({});
	/** The hub answered for this place. */
	loaded = $state(false);
	/** Why the place's settings could not be read; what is shown then is not the place's. */
	unread = $state('');
	errors = $state<Record<string, string>>({});

	constructor(workspace: string, project: string | null) {
		this.workspace = workspace;
		this.project = project;
		this.scope = project === null ? 'workspace' : 'project';
	}

	get #at() {
		return { workspace: this.workspace, project: this.project ?? undefined };
	}

	get<T>(key: string): T {
		const held = this.#held[key];
		return held ? (held.value as T) : shared.get<T>(key);
	}

	isSet(key: string): boolean {
		return this.#held[key]?.from === this.scope;
	}

	from(key: string): SettingScope | null {
		return this.#held[key] ? this.#held[key].from : shared.from(key);
	}

	lower(key: string): SettingLower[] {
		return this.#lower[key] ?? [];
	}

	/** Sets the setting for this place. It shows at once and goes back when the hub refuses it. */
	async set(key: string, value: unknown): Promise<boolean> {
		if (readOnly(this.errors, key)) return false;
		const before = this.#held[key];
		this.#held[key] = { value, from: this.scope, updated_at: Date.now(), updated_by: null };
		delete this.errors[key];
		try {
			this.#held[key] = await putSetting(key, value, this.#at);
			return true;
		} catch (e) {
			if (before) this.#held[key] = before;
			else delete this.#held[key];
			this.#failed(key, e);
			return false;
		}
	}

	/** Takes this place's own value away: the place above decides again. */
	async reset(key: string): Promise<boolean> {
		if (readOnly(this.errors, key)) return false;
		delete this.errors[key];
		try {
			this.#held[key] = await resetSetting(key, this.#at);
			return true;
		} catch (e) {
			this.#failed(key, e);
			return false;
		}
	}

	#failed(key: string, e: unknown) {
		const why = whyNot(e);
		if (why === null) shared.unauthorized = true;
		else this.errors[key] = why;
	}

	/** Reads this place's settings from the hub; what is shown stays when it is away. */
	async load(): Promise<void> {
		const unread = access.why('settings:read');
		if (unread !== undefined) return void (this.unread = unread);
		try {
			const { values, lower } = await fetchSettings(this.#at);
			this.#held = values;
			this.#lower = lower ?? {};
			this.loaded = true;
			this.unread = '';
		} catch (e) {
			const why = whyNot(e);
			if (why === null) shared.unauthorized = true;
			// NOTE: once read, what is shown stays the place's while the hub is away
			else if (!this.loaded) this.unread = why;
		}
	}
}
