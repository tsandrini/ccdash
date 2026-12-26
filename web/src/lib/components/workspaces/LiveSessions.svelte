<script lang="ts">
	// The sessions that keep a workspace from being archived or deleted.
	import type { LiveSession } from '#lib/api/types.js';
	import { live } from '#lib/live/store.svelte.js';

	let { sessions, ws }: { sessions: LiveSession[]; ws: string } = $props();
</script>

{#if sessions.length}
	<section class="rounded-lg border border-destructive/50 bg-destructive/5 p-3 text-sm">
		<p class="font-medium">Sessions work in {live.wsName(ws)}. Stop them first:</p>
		<ul class="list-disc pl-5">
			{#each sessions as s (s.id)}
				<li>
					<a class="underline" href="/sessions/{s.id}">{s.title ?? s.id.slice(0, 8)}</a> on {s.host}
				</li>
			{/each}
		</ul>
	</section>
{/if}
