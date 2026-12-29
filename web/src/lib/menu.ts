// What can be done with a thing, as data: one list of rows for its "…"
// and for a right click on it, so that the two never differ. Drawn by
// `app/MenuItems.svelte`, opened by `context-menu.svelte.ts`.

import type { Component } from 'svelte';

export type MenuItem = {
	/** Names it within its menu, and in the tests. */
	id: string;
	/** What it does; one that asks first, or opens a form, ends in "…". */
	label: string;
	icon: Component;
	/** Ends or deletes something. */
	destructive?: boolean;
	/** What comes of it, in a line under the label. */
	about?: string;
	/** Why it cannot be done now: it is shown switched off with this. */
	why?: string | null;
} & (
	| { run: () => unknown; href?: undefined; download?: undefined }
	/** A link, opened in a new tab; with `download` a file, kept under that name. */
	| { href: string; download?: string; run?: undefined }
);

export type Menu = {
	/** What it is about: read out, and the title of a phone's sheet. */
	label: string;
	/** Where the thing's own link leads. Another link inside it is about
	 * something else, and keeps the browser's menu. */
	href?: string;
	/** The rows, a line between the groups; empty groups are left out. */
	groups: MenuItem[][];
};

/** The groups that have rows: what is drawn, a line between them. */
export const filled = (groups: MenuItem[][]): MenuItem[][] => groups.filter((g) => g.length > 0);

/** Whether a menu has anything to offer. */
export const hasItems = (menu: Menu | null): menu is Menu =>
	menu !== null && filled(menu.groups).length > 0;

/** Where a right click happened, as far as it decides whose menu opens. */
export type Click = {
	/** An element further in has answered it. */
	taken: boolean;
	/** Shift is held: the way to the browser's own menu. */
	shift: boolean;
	/** It is in a field, an editor or a terminal. */
	field: boolean;
	/** It is on text that was selected before it. */
	selected: boolean;
	/** It is on a link inside the thing that leads elsewhere. */
	elsewhere?: boolean;
};

/**
 * Whether a right click is ccdash's to answer. The browser keeps its own
 * menu where that is the one wanted: to paste, to correct a word, to copy
 * what is selected.
 *
 * @param click - What is known of the click.
 * @returns False where the browser's menu is to open.
 */
export const isOurs = (click: Click): boolean =>
	!click.taken && !click.shift && !click.field && !click.selected && !click.elsewhere;
