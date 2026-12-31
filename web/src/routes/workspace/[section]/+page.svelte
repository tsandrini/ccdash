<script lang="ts">
	// The Workspace area: the workspace root as one logical tree on every
	// machine, in sections (overview, units, machines, statistics,
	// configuration). The live view is polled here and handed to the
	// section shown.
	import { page } from '$app/state';
	import { background, Unauthorized } from '#lib/api/client.js';
	import { fetchWorkspace, type WorkspaceView } from '#lib/api/index.js';
	import Config from '#lib/components/workspace/Config.svelte';
	import Machines from '#lib/components/workspace/Machines.svelte';
	import Overview from '#lib/components/workspace/Overview.svelte';
	import Stats from '#lib/components/workspace/Stats.svelte';
	import UnitsSection from '#lib/components/workspace/UnitsSection.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { SECTIONS, bundleOf, type Section } from '#lib/workspace.js';
	import InBar from '#lib/components/shell/InBar.svelte';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import Views from '#lib/components/shell/Views.svelte';

	const POLL_MS = 3000;

	const views = {
		overview: Overview,
		units: UnitsSection,
		machines: Machines,
		config: Config
	};

	const section = $derived<Section>(
		SECTIONS.find(([id]) => id === page.params.section)?.[0] ?? 'overview'
	);
	const View = $derived(section === 'stats' ? Overview : views[section]);

	let view = $state<WorkspaceView | null>(null);
	let error = $state('');
	let off = $state(false);

	async function load() {
		try {
			view = await fetchWorkspace();
			error = '';
			off = false;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else if ((e as { status?: number }).status === 404) off = true;
			else error = (e as Error).message;
		}
	}

	$effect(() => {
		if (!live.ready) return;
		load();
		const timer = setInterval(() => background(load), POLL_MS);
		return () => clearInterval(timer);
	});

	/** The view narrowed to the bar's workspaces (a workspace is a bundle
	 * here) and host; the configuration stays whole. */
	const scoped = $derived.by((): WorkspaceView | null => {
		if (!view) return null;
		const { ws, hosts } = scope.current;
		const onHost = (name: string) => !hosts.length || hosts.includes(name);
		const inWs = (unit: string) => !ws.length || ws.includes(bundleOf(unit));
		return {
			...view,
			hosts: view.hosts.filter((h) => onHost(h.host)),
			units: view.units.filter((u) => inWs(u.unit)),
			new_dirs: view.new_dirs.filter((d) => inWs(d.unit)),
			held: view.held.filter((h) => inWs(h.unit) && onHost(h.host)),
			conflicts: view.conflicts.filter((c) => inWs(c.unit) && onHost(c.host))
		};
	});
	const needs = $derived(
		scoped
			? scoped.conflicts.length +
					scoped.held.length +
					scoped.new_dirs.filter((d) => d.state === 'waiting').length
			: 0
	);
</script>

<div class="mx-auto flex max-w-6xl flex-col gap-4 p-3 sm:p-4">
	<PageHead title="Workspace sync" />
	<InBar place="views">
		<Views
			label="Workspace section"
			views={SECTIONS.map(([id, label]) => ({
				id,
				label,
				href: `/workspace/${id}`,
				wants: id === 'overview' ? needs : 0
			}))}
			now={section}
		/>
	</InBar>
	{#if off}
		<p class="text-sm text-muted-foreground">
			The workspace sync is off on this hub (<code class="font-mono">workspace.enable</code>).
		</p>
	{:else if error && !view}
		<p class="text-sm text-critical" role="alert">{error}</p>
	{:else if scoped}
		{#if error}<p class="text-xs text-critical" role="alert">{error}</p>{/if}
		{#if section === 'stats'}
			<Stats view={scoped} />
		{:else}
			<View view={scoped} onchange={load} />
		{/if}
	{:else}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{/if}
</div>
