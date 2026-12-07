// Which place the settings rows on a page read and set: everywhere (the
// Settings pages, the default), or the workspace or project whose page it is.
import { getContext, setContext } from 'svelte';
import { shared, type SettingsPlace } from '#lib/settings.svelte.js';

const PLACE = Symbol('settings place');

/**
 * Makes the rows under a component read and set a place's settings.
 *
 * @param place - asked on every use, so a page that moves to another
 * project takes its rows along
 */
export function providePlace(place: () => SettingsPlace) {
	setContext(PLACE, place);
}

/** The place the rows here are about: `shared` unless a page gave another. */
export function placeHere(): () => SettingsPlace {
	return getContext<(() => SettingsPlace) | undefined>(PLACE) ?? (() => shared);
}
