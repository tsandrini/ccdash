// What a group of settings offers the rows in it.
import { getContext, setContext } from 'svelte';

const GROUP = Symbol('settings group');

export interface SettingsGroupContext {
	/** Unfolds the group, at once: a row in it is being pointed at. */
	reveal(): void;
}

/** Called by a `SettingsGroup` for its rows. */
export function provideGroup(group: SettingsGroupContext) {
	setContext(GROUP, group);
}

/** The group a row sits in, when it sits in one. */
export function groupOfRow(): SettingsGroupContext | undefined {
	return getContext<SettingsGroupContext | undefined>(GROUP);
}
