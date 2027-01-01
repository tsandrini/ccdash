<script lang="ts">
	// The limits with a reading, each over its window.
	import { access } from '#lib/access.svelte.js';
	import { background, Unauthorized } from '#lib/api/client.js';
	import { fetchLimitTracks, type LimitTrack } from '#lib/api/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import LimitTile from './LimitTile.svelte';
	import Section from './Section.svelte';

	const EVERY_MS = 60_000;

	let tracks = $state.raw<LimitTrack[]>([]);
	let timer: ReturnType<typeof setTimeout> | null = null;

	const limits = $derived.by(() => {
		const r = live.rateLimits;
		if (!r) return [];
		return [
			{ key: 'five_hour', name: '5 hours', limit: r.five_hour },
			{ key: 'seven_day', name: '7 days', limit: r.seven_day },
			...r.scoped.map((l) => ({ key: l.label, name: l.label, limit: l }))
		].filter((l) => l.limit);
	});

	async function load() {
		try {
			tracks = (await fetchLimitTracks()).tracks;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
		}
	}

	// NOTE: a new reading moves the line's end by itself; this picks up its
	// history and pace, at most once in a while
	$effect(() => {
		void live.rateLimits?.updated_at;
		if (!live.ready || !access.can('analytics:read') || timer) return;
		timer = setTimeout(
			() => {
				timer = null;
				void background(load);
			},
			tracks.length ? EVERY_MS : 0
		);
	});
	$effect(() => () => {
		if (timer) clearTimeout(timer);
	});
</script>

{#if limits.length && access.can('analytics:read')}
	<Section title="Limits" href="/analytics/limits" all="Analytics" testid="now-limits">
		<div class="flex flex-wrap gap-2">
			{#each limits as l (l.key)}
				<LimitTile name={l.name} limit={l.limit} track={tracks.find((t) => t.key === l.key)} />
			{/each}
		</div>
	</Section>
{/if}
