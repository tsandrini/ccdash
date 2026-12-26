<script lang="ts">
	// The live sessions of a project, or at a workspace's root, with what
	// each claims.
	import type { Session } from '#lib/api/types.js';
	import Clock from '#lib/components/app/Clock.svelte';
	import StateBadge from '#lib/components/app/StateBadge.svelte';
	import { label, shown } from '#lib/session.js';

	let { sessions }: { sessions: Session[] } = $props();
</script>

{#if sessions.length}
	<ul class="flex flex-col gap-1">
		{#each sessions as s (s.id)}
			<li class="flex items-center gap-2 text-xs">
				<StateBadge activity={shown(s)} />
				<a class="truncate font-medium hover:underline" href="/sessions/{s.id}">{label(s)}</a>
				{#if s.claim}<span class="truncate text-muted-foreground" title={s.claim.what}
						>{s.claim.what}</span
					>{/if}
				<Clock since={s.activity_since} class="ml-auto" />
			</li>
		{/each}
	</ul>
{/if}
