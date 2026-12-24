// Where a page's own side pane goes (a session's Changes and Terminal),
// from the room the shell leaves it. Apart from `shell.svelte.ts`, which
// asks the screen, so it is tested on its own.

/** Next to the page, below it, or over it as a sheet. */
export type Aside = 'beside' | 'under' | 'over';

/**
 * The place of a page's side pane.
 *
 * @param screen.roomy - 1024 px or wider: the shell's pane can stand beside the page.
 * @param screen.wide - 1280 px or wider: room for a third column.
 * @param screen.portrait - Taller than wide.
 * @param pane - The shell's own pane stands beside the page.
 * @returns `under` on a vertical monitor, which has height to spare;
 *   `beside` with room for it; else `over`.
 */
export function asideOf(
	{ roomy, wide, portrait }: { roomy: boolean; wide: boolean; portrait: boolean },
	pane: boolean
): Aside {
	if (!roomy) return 'over';
	if (wide) return 'beside';
	if (portrait) return 'under';
	return pane ? 'over' : 'beside';
}
