<script lang="ts">
	// Who made or decided a version: a device, a machine, or a session
	// with a link to it.
	import type { HarnessOrigin } from '#lib/api/types.js';
	import { sessionOf, whoOf } from '#lib/harness.js';

	let { origin }: { origin: HarnessOrigin | null | undefined } = $props();

	const session = $derived(origin ? sessionOf(origin) : null);
</script>

{#if session}
	<a href="/sessions/{session}" class="underline-offset-2 hover:underline" title={session}
		>{whoOf(origin)}</a
	>
{:else}
	{whoOf(origin)}
{/if}
