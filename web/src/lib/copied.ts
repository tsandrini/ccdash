// Copying from a menu, whose item is gone by the time it is done: a line at
// the foot of the page says so. A button says it itself (`app/CopyButton`).

import { told } from './told.svelte';
import { copyText } from './utils';

/**
 * Copies `text` and says that it did, or that the browser refused.
 *
 * @param text - What goes to the clipboard.
 * @param what - What it is, at the start of the line: "Link", "Path".
 * @returns Whether it was copied.
 */
export async function copyAndSay(text: string, what = 'Text'): Promise<boolean> {
	const ok = await copyText(text);
	if (ok) told.done(`${what} copied`);
	else told.say(`The browser refused the clipboard: ${what.toLowerCase()} not copied.`, true);
	return ok;
}
