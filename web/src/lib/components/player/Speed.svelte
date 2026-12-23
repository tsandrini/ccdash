<script lang="ts">
	// The speed of the page's players: a button that says it and opens the
	// list to pick another from. Every player shows the same.
	import * as Menu from '#lib/components/ui/dropdown-menu/index.js';
	import { RATES } from '#lib/player/player.js';
	import type { Track } from '#lib/player/track.svelte.js';

	let {
		track,
		open = $bindable(false),
		to,
		testid,
		class: className
	}: {
		track: Track;
		/** The list is open. */
		open?: boolean;
		/** What the list is put in: the player itself while it fills the
		 * screen, where nothing else shows. Default: the page. */
		to?: HTMLElement;
		testid: string;
		/** The button's looks. */
		class?: string;
	} = $props();
</script>

<Menu.Root bind:open>
	<Menu.Trigger
		class={className}
		aria-label="Speed: {track.rate}×"
		title="Speed"
		data-testid={testid}>{track.rate}×</Menu.Trigger
	>
	<Menu.Content align="center" side="top" class="w-auto min-w-24" portalProps={{ to }}>
		<Menu.RadioGroup
			bind:value={() => String(track.rate), (rate) => track.setRate(Number(rate))}
			aria-label="Speed"
		>
			{#each RATES as rate (rate)}
				<Menu.RadioItem value={String(rate)} closeOnSelect class="tabular-nums"
					>{rate}×</Menu.RadioItem
				>
			{/each}
		</Menu.RadioGroup>
	</Menu.Content>
</Menu.Root>
