<script lang="ts">
	// The pane stays beside the page, or slides over it and goes again: kept
	// for windows of this shape.
	import PinIcon from '@lucide/svelte/icons/pin';
	import { Button } from '#lib/components/ui/button/index.js';
	import { shell } from '#lib/shell.svelte.js';
	import { cn } from '#lib/utils.js';

	const stays = $derived(shell.places.pane === 'stays');
</script>

<Button
	variant="ghost"
	size="icon-sm"
	class="-mr-1 shrink-0"
	aria-label="Keep it beside the page"
	aria-pressed={stays}
	title={stays
		? 'It stays beside the page. Let it slide over the page instead'
		: 'Keep it beside the page'}
	data-testid="pane-pin"
	onclick={() => shell.pinPane(!stays)}
	><PinIcon class={cn(stays ? 'fill-current' : 'rotate-45 text-muted-foreground')} /></Button
>
