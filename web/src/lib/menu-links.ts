// What the browser's own menu has for a link, and for a path in a row: a
// menu that takes its place offers them.

import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
import CopyIcon from '@lucide/svelte/icons/copy';
import LinkIcon from '@lucide/svelte/icons/link';
import type { MenuItem } from './menu';
import { told } from './told.svelte';
import { copyText } from './utils';

export const newTab = (href: string): MenuItem => ({
	id: 'new-tab',
	label: 'Open in new tab',
	icon: ExternalLinkIcon,
	href
});

/** Copies `text`; `what` it is stands in the line that says so. */
async function copy(text: string, what: string) {
	const copied = await copyText(text);
	told.say(
		copied ? `${what} copied.` : `The browser did not let the ${what.toLowerCase()} be copied.`,
		!copied
	);
}

export const copyLink = (href: string): MenuItem => ({
	id: 'copy-link',
	label: 'Copy link',
	icon: LinkIcon,
	run: () => copy(new URL(href, location.origin).href, 'Link')
});

/** NOTE: on a touch screen the text of a row with a menu cannot be selected. */
export const copyPath = (path: string): MenuItem => ({
	id: 'copy-path',
	label: 'Copy path',
	icon: CopyIcon,
	run: () => copy(path, 'Path')
});
