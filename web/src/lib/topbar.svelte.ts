// What a page puts into the shell's top bar in place of the scope's chips.
import type { Snippet } from 'svelte';
class TopBar {
	content = $state<Snippet | null>(null);
}
export const topbar = new TopBar();
