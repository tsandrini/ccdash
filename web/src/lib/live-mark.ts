// The mark of a dev server of the live stack (`just live`): its tabs'
// titles start with it, so they are told from each other and from the
// deployed panel ("◆ ccdash real · Sessions · ccdash"). The mark comes
// from `vite.config.ts` and is empty in the build, where none of this
// runs.

/**
 * A title with the mark before it.
 *
 * @param title - The page's title, marked already or not.
 * @param mark - What the title starts with: "◆ ccdash real".
 * @returns The title, the mark before it once.
 *
 * @example
 * marked('Sessions · ccdash', '◆ ccdash real') // '◆ ccdash real · Sessions · ccdash'
 */
export function marked(title: string, mark: string): string {
	return title.startsWith(`${mark} · `) ? title : `${mark} · ${title}`;
}

/**
 * Keeps the mark before the document's title, whichever page sets it.
 *
 * @param mark - What every title starts with from now on.
 * @returns The observer that does it; `disconnect()` ends it.
 */
export function keepMarked(mark: string): MutationObserver {
	const apply = () => {
		const title = marked(document.title, mark);
		// NOTE: only when it differs: the change is observed again
		if (title !== document.title) document.title = title;
	};
	const observer = new MutationObserver(apply);
	observer.observe(document.head, { childList: true, subtree: true, characterData: true });
	apply();
	return observer;
}
