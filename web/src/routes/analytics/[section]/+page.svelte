<script lang="ts">
	// Analytics: one payload for the scope and range in the topbar, shown
	// by the section in the path; reloaded as the scope or range changes
	// and every five minutes while the range reaches now.
	import { shell } from '#lib/shell.svelte.js';
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { background } from '#lib/api/client.js';
	import { fetchAnalytics } from '#lib/api/index.js';
	import { SECTIONS, sectionOf, type Section } from '#lib/analytics.js';
	import ContextSection from '#lib/components/analytics/ContextSection.svelte';
	import LimitsSection from '#lib/components/analytics/LimitsSection.svelte';
	import OverviewSection from '#lib/components/analytics/OverviewSection.svelte';
	import ParallelSection from '#lib/components/analytics/ParallelSection.svelte';
	import PermissionsSection from '#lib/components/analytics/PermissionsSection.svelte';
	import ProjectsSection from '#lib/components/analytics/ProjectsSection.svelte';
	import TokensSection from '#lib/components/analytics/TokensSection.svelte';
	import TurnsSection from '#lib/components/analytics/TurnsSection.svelte';
	import WaitsSection from '#lib/components/analytics/WaitsSection.svelte';
	import WorktreesSection from '#lib/components/analytics/WorktreesSection.svelte';
	import { encodeRange, rangeParams, reachesNow, type Range } from '#lib/range.js';
	import { live } from '#lib/live/store.svelte.js';
	import { rangeState } from '#lib/range.svelte.js';
	import { analyticsData } from '#lib/ranged.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import PageHead from '#lib/components/shell/PageHead.svelte';

	const views = {
		overview: OverviewSection,
		waits: WaitsSection,
		parallel: ParallelSection,
		limits: LimitsSection,
		projects: ProjectsSection,
		worktrees: WorktreesSection,
		turns: TurnsSection,
		context: ContextSection,
		tokens: TokensSection,
		permissions: PermissionsSection
	};

	const section = $derived<Section>(sectionOf(page.params.section));
	const View = $derived(views[section]);

	function load(range: Range, workspace?: string, host?: string, force = false) {
		const tz = -new Date().getTimezoneOffset();
		const key = `${encodeRange(range)}|${tz}|${workspace ?? ''}|${host ?? ''}`;
		analyticsData.load(
			key,
			() => fetchAnalytics({ ...rangeParams(range, rangeState.now()), tz, workspace, host }),
			force
		);
	}

	$effect(() => {
		if (!live.ready) return;
		const { workspace, host } = scope.params();
		const range = rangeState.current;
		untrack(() => load(range, workspace, host));
		if (!reachesNow(range, rangeState.now())) return;
		const timer = setInterval(() => background(() => load(range, workspace, host, true)), 300_000);
		return () => clearInterval(timer);
	});
</script>

<div class="mx-auto flex max-w-6xl flex-col gap-3 p-3 sm:p-4">
	<PageHead
		title={SECTIONS.find(([id]) => id === section)?.[1] ?? 'Analytics'}
		crumbs={shell.phone ? [] : [{ label: 'Analytics', href: '/analytics/overview' }]}
	/>
	{#if analyticsData.error}
		<p class="text-sm text-critical" role="alert">{analyticsData.error}</p>
	{:else if !analyticsData.data}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{:else}
		<div class="flex flex-col gap-3 transition-opacity" class:opacity-60={analyticsData.loading}>
			<View data={analyticsData.data} />
		</div>
	{/if}
</div>
