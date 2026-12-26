<script lang="ts">
	// Under a setting some workspace or project has its own value for:
	// which ones, each a link to where it is set.
	import { live } from '#lib/live/store.svelte.js';
	import { definitionOf, type SettingsPlace } from '#lib/settings.svelte.js';
	import { sayValue } from '#lib/settings.js';

	let { key, place }: { key: string; place: SettingsPlace } = $props();

	const def = $derived(definitionOf(key));
	const lower = $derived(place.lower(key));
	const href = (workspace: string, project: string | null) =>
		`/projects/${encodeURIComponent(workspace)}${project ? `/${encodeURIComponent(project)}` : ''}?tab=settings#${key}`;
</script>

{#if lower.length}
	<p data-testid="setting-lower">
		Its own value in
		{#each lower as l, i (`${l.workspace}/${l.project ?? ''}`)}
			{i ? ', ' : ''}<a class="underline underline-offset-2" href={href(l.workspace, l.project)}
				><span class="font-medium text-foreground"
					>{l.project
						? `${live.wsName(l.workspace)} / ${l.project}`
						: live.wsName(l.workspace)}</span
				></a
			>
			({sayValue(def.kind, l.value)}){/each}.
	</p>
{/if}
