<script lang="ts">
	// The logo with ccdash's name, and under it how the panel is connected.
	import { live } from '#lib/live/store.svelte.js';

	const colour = $derived(
		{
			live: 'bg-your-turn',
			connecting: 'bg-warning',
			reconnecting: 'bg-warning animate-pulse',
			offline: 'bg-critical'
		}[live.conn.kind]
	);
</script>

<div class="flex min-w-0 items-center gap-2.5" data-testid="brand">
	<img src="/icon.svg" alt="" width="32" height="32" class="shrink-0" />
	<div class="flex min-w-0 flex-col gap-0.5">
		<span class="text-base leading-tight font-semibold tracking-tight text-foreground">ccdash</span>
		<span class="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground" role="status">
			<i class="size-1.5 shrink-0 rounded-full {colour}" aria-hidden="true"></i>
			<span class="truncate">{live.conn.text}{live.host ? ` · hub on ${live.host}` : ''}</span>
		</span>
	</div>
</div>
