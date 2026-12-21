// The settings a rig keeps and takes: which of a hub's settings were set
// (the rest are its defaults) and which of them since it started, which
// of those are a writer's own looks and editor (what `just rig prefs`
// brings from another hub), and whether steps can type on a hub as its
// settings stand. Reading only: nothing here asks a hub, so the tests
// read it too (`tests/prefs.test.ts`). `rig-settings.mjs` asks the hubs,
// `viewports.mjs` refuses the steps.

/** A setting as `GET /api/v1/settings` answers it. */
export type Answered = { value: unknown; from: string | null };

/** The sections that are how the panel looks and how its field is written in. */
export const PREFS = ['appearance.', 'composer.', 'graph.'] as const;

/**
 * In those sections, what is a writer's texts and no look: not brought
 * to another hub, where a picture of a chat would show them.
 */
export const TEXTS: readonly string[] = ['composer.quick_replies', 'composer.templates'];

/**
 * What a file of settings holds once parsed: the object itself, or
 * nothing where it is none (a file cut short, another program's).
 *
 * @param parsed What `JSON.parse` gave.
 * @returns Key to value; `{}` for anything that is not a plain object.
 * @example
 * asSet({ 'composer.vim': 'on' }) // { 'composer.vim': 'on' }
 * asSet(null) // {}
 * asSet(['composer.vim']) // {}
 */
export function asSet(parsed: unknown): Record<string, unknown> {
	return parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed)
		? (parsed as Record<string, unknown>)
		: {};
}

/**
 * The settings set for the whole hub, with their values: what a restart
 * of a rig puts back.
 *
 * @param values The `values` of the hub's answer, asked without a place.
 * @returns Key to value, sorted by key. A default is left out, and so is
 *   what is set for one workspace or project only.
 * @example
 * setHere({ 'composer.vim': { value: 'on', from: 'everywhere' } }) // { 'composer.vim': 'on' }
 * setHere({ 'composer.vim': { value: 'off', from: null } }) // {}
 */
export function setHere(values: Record<string, Answered>): Record<string, unknown> {
	const out: Record<string, unknown> = {};
	for (const key of Object.keys(values).sort())
		if (values[key].from === 'everywhere') out[key] = values[key].value;
	return out;
}

/**
 * What was set on a hub since it started: the data a rig starts with
 * sets a setting or two of its own, and a copy of a backup has its
 * hub's, neither of which is the writer's deed on the rig.
 *
 * @param set What {@link setHere} gives now.
 * @param fresh What it gave when the hub had just started.
 * @returns The settings of `set` that `fresh` did not have with that value.
 * @example
 * since({ 'composer.vim': 'on', 'knowledge.reflect': false }, { 'knowledge.reflect': false }) // { 'composer.vim': 'on' }
 */
export function since(
	set: Record<string, unknown>,
	fresh: Record<string, unknown>
): Record<string, unknown> {
	const same = (key: string) =>
		key in fresh && JSON.stringify(fresh[key]) === JSON.stringify(set[key]);
	return Object.fromEntries(Object.entries(set).filter(([key]) => !same(key)));
}

/**
 * Of the settings that were set, the looks and the editor ({@link PREFS}):
 * a writer's own, which make another hub's panel theirs and change
 * nothing of what that hub does.
 *
 * @param set What {@link setHere} gave.
 * @returns The same, without the other sections and without the
 *   writer's texts ({@link TEXTS}).
 * @example
 * prefsOf({ 'composer.vim': 'on', 'notify.desk': true }) // { 'composer.vim': 'on' }
 * prefsOf({ 'composer.quick_replies': ['Go on'] }) // {}
 */
export function prefsOf(set: Record<string, unknown>): Record<string, unknown> {
	return Object.fromEntries(
		Object.entries(set).filter(
			([key]) => PREFS.some((section) => key.startsWith(section)) && !TEXTS.includes(key)
		)
	);
}

/**
 * How a hub's Vim keys are set. Steps press keys and fill fields as the
 * default settings take them, which Vim keys do not ({@link vimAt}).
 *
 * @param values The `values` of the hub's answer.
 * @returns `null` for off, else how they are set (`auto`, `on`).
 * @example
 * vimKeys({ 'composer.vim': { value: 'auto', from: 'everywhere' } }) // 'auto'
 * vimKeys({ 'composer.vim': { value: 'off', from: null } }) // null
 */
export function vimKeys(values: Record<string, Answered>): string | null {
	const value = values['composer.vim']?.value;
	return value === undefined || value === 'off' ? null : String(value);
}

/**
 * Whether Vim keys are on at a viewport: `on` everywhere, `auto` where
 * there is a mouse and not on a touch screen, as the panel decides it.
 *
 * @param vim What {@link vimKeys} gave.
 * @param touch Whether the viewport is a touch screen.
 * @example
 * vimAt('auto', true) // false
 * vimAt('auto', false) // true
 * vimAt(null, false) // false
 */
export function vimAt(vim: string | null, touch: boolean): boolean {
	return vim === 'auto' ? !touch : vim !== null && vim !== 'off';
}

/**
 * Keys in a line for a person: the first few named, the rest counted.
 *
 * @param keys The settings' keys.
 * @param most How many are named.
 * @returns `composer.vim, graph.view and 3 more`; `none` for none.
 */
export function named(keys: readonly string[], most = 4): string {
	if (!keys.length) return 'none';
	const shown = keys.slice(0, most).join(', ');
	return keys.length > most ? `${shown} and ${keys.length - most} more` : shown;
}
