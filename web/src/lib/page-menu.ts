// The menu behind "Actions": what can be done with what a page shows, and
// what the browser has for its address, which the installed app does not show.

import type { Menu, MenuItem } from './menu';
import { copyLink, newTab } from './menu-links';

/**
 * The menu of a whole page.
 *
 * @param label - What the page is about.
 * @param groups - What can be done with it, as the thing's own menu has it.
 * @param href - The page's address.
 * @returns The groups, the page's address after them, and what ends or
 *   deletes something last.
 */
export function pageMenu(label: string, groups: MenuItem[][], href: string): Menu {
	const own = groups.map((g) => g.filter((i) => i.id !== 'new-tab' && i.id !== 'copy-link'));
	const ends = own.filter((g) => g.some((i) => i.destructive));
	return {
		label,
		groups: [...own.filter((g) => !ends.includes(g)), [newTab(href), copyLink(href)], ...ends]
	};
}
