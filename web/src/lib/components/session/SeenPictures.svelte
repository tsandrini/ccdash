<script lang="ts">
	// The pictures Claude looked at in a run of steps, under it and outside
	// its fold: small, in their own proportions before they load, each
	// opening large over the page. A long run shows the first few and says
	// how many more there are.
	import ImageOffIcon from '@lucide/svelte/icons/image-off';
	import { useMedia } from '#lib/media.svelte.js';
	import { seenIn, thumb } from '#lib/seen.js';
	import type { Item } from '#lib/api/types.js';

	let { items }: { items: Item[] } = $props();

	const VISIBLE = 6;
	const HEIGHT = 112;

	const media = useMedia();
	let all = $state(false);
	/** Links that were renewed once already. */
	const renewed: Record<string, true> = {};

	const pictures = $derived(seenIn(items));
	const shown = $derived(all ? pictures : pictures.slice(0, VISIBLE));

	$effect(() => {
		for (const p of shown) media.want(p.id, p.at);
	});

	function onerror(id: string) {
		if (renewed[id]) return;
		renewed[id] = true;
		media.renew(id);
	}
</script>

{#if pictures.length}
	<div class="flex max-w-full flex-wrap gap-2" data-testid="seen-pictures">
		{#each shown as p (p.id)}
			{@const row = media.rows[p.id]}
			{@const box = thumb(p.width, p.height, HEIGHT)}
			{#if row === null}
				<span
					class="flex items-center gap-1.5 self-start rounded-md border border-dashed px-2 py-1 text-xs text-muted-foreground"
					data-testid="seen-gone"
				>
					<ImageOffIcon class="size-3.5 shrink-0" />
					{p.name} is not kept
				</span>
			{:else}
				<a
					id="media-{p.id}"
					href={row?.url}
					target="_blank"
					rel="noopener noreferrer"
					class="block max-w-full overflow-hidden rounded-md border bg-muted outline-ring focus-visible:outline-2 {row
						? ''
						: 'animate-pulse'}"
					style="height: {box.height}px; width: {box.width}px"
					title={p.name}
					aria-label="Open {p.name}"
					data-testid="seen-picture"
					data-loaded={Boolean(row)}
					onclick={(e) => media.open(p.id, e)}
				>
					{#if row}
						<img
							src={row.url}
							alt={p.name}
							loading="lazy"
							class="size-full object-contain"
							onerror={() => onerror(p.id)}
						/>
					{/if}
				</a>
			{/if}
		{/each}
		{#if pictures.length > shown.length}
			<button
				type="button"
				class="rounded-md border bg-muted/40 px-3 text-sm text-muted-foreground hover:bg-accent/50"
				style="height: {HEIGHT}px"
				aria-label="Show {pictures.length - shown.length} more pictures"
				data-testid="seen-more"
				onclick={() => (all = true)}>+{pictures.length - shown.length}</button
			>
		{/if}
	</div>
{/if}
