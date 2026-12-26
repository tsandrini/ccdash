<script lang="ts">
	// Where a workspace is on one machine: the owner walks to the directory
	// it lies in, or to it. Its name is not theirs to pick: it is the
	// workspace's identifier on every machine.
	import { Unauthorized } from '#lib/api/client.js';
	import { lookAt } from '#lib/api/index.js';
	import type { LookedAt, MachineChoice } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { factsText, placeIn, sentence } from '#lib/workspace-registry.js';
	import DirectoryPicker from './DirectoryPicker.svelte';

	let {
		host,
		id,
		start = '~',
		busy = false,
		onchoose,
		oncancel
	}: {
		host: string;
		/** The workspace's identifier. */
		id: string;
		/** Where the owner starts to look. */
		start?: string;
		busy?: boolean;
		onchoose: (choice: MachineChoice) => void;
		oncancel: () => void;
	} = $props();

	const uid = $props.id();
	// svelte-ignore state_referenced_locally
	let directory = $state(start);
	let seen = $state<LookedAt | null>(null);
	let unseen = $state('');
	/** What is where the workspace would be; null while it is asked. */
	let place = $state<LookedAt | null>(null);

	$effect(() => {
		const [at, h, name] = [seen, host, id];
		place = null;
		if (!at || !name) return;
		const path = placeIn(at.directory, name);
		if (path === at.directory) {
			place = at;
			return;
		}
		let stale = false;
		lookAt(h, path).then(
			(found) => {
				if (!stale) place = found;
			},
			(e: Error) => {
				if (stale) return;
				if (e instanceof Unauthorized) live.needToken = true;
				else unseen = e.message;
			}
		);
		return () => {
			stale = true;
		};
	});

	const wrong = $derived(
		unseen ||
			place?.problem ||
			(seen && !seen.facts.exists && place !== seen ? `${host} has no ${seen.directory}` : '')
	);
</script>

<div class="flex flex-col gap-2 text-sm" data-testid="place-picker">
	<DirectoryPicker
		{host}
		bind:value={directory}
		bind:seen
		ticks={false}
		label="Where {id} is on {host}"
		onfail={(why) => (unseen = why)}
		describedby="{uid}-place"
	/>
	<p id="{uid}-place" class="text-xs" data-testid="place-is">
		{#if wrong}
			<span class="text-destructive">{sentence(wrong)}</span>
		{:else if place}
			<span class="font-mono break-all">{place.directory}</span>
			<span class="text-muted-foreground"
				>{place.facts.exists
					? `is there: ${factsText(place.facts)}`
					: 'is not there yet: it will be made'}</span
			>
		{:else}
			<span class="text-muted-foreground">Asking {host}…</span>
		{/if}
	</p>
	<div class="flex flex-wrap items-center gap-2">
		<Button
			size="sm"
			type="button"
			disabled={!place || wrong !== '' || busy}
			onclick={() =>
				place && onchoose({ do: place.facts.exists ? 'use' : 'make', path: place.directory })}
			>{place && !place.facts.exists ? 'Make it there' : 'Use this directory'}</Button
		>
		<Button variant="ghost" size="sm" type="button" onclick={oncancel}>Cancel</Button>
	</div>
</div>
