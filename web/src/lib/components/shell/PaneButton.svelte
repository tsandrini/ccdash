<script lang="ts">
	// Shows the pane beside the rail, or puts it away.
	import { page } from '$app/state';
	import PanelLeftIcon from '@lucide/svelte/icons/panel-left';
	import { Button } from '#lib/components/ui/button/index.js';
	import { viewOf } from '#lib/nav-views.js';
	import { shell } from '#lib/shell.svelte.js';

	const view = $derived(viewOf(page.url.pathname));
	const open = $derived(shell.docked || shell.peek);
</script>

<Button
	variant="ghost"
	size="icon-sm"
	class="shrink-0"
	aria-label={open ? 'Hide the pane' : 'Show the pane'}
	aria-pressed={open}
	title={open ? 'Hide the pane' : view ? `${view.label}: its pages` : 'Sessions'}
	data-testid="pane-button"
	onclick={() => shell.togglePane()}><PanelLeftIcon /></Button
>
