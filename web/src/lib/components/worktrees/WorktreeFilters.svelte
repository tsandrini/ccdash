<script lang="ts">
	// The Worktrees area's two filters, for the toolbar of either view: the
	// repositories and the states, each several at once, with how many
	// worktrees each choice has.
	import FacetFilter, { type Facet } from '#lib/components/data-table/FacetFilter.svelte';
	import { TASK_STATES, type TaskFacts } from '#lib/worktrees.js';

	let {
		facts,
		repos = $bindable([]),
		states = $bindable([]),
		withRepos = true,
		onchange
	}: {
		/** Every task the view could show, before these filters. */
		facts: TaskFacts[];
		/** The chosen repositories (`<workspace>/<project>`). */
		repos?: string[];
		/** The chosen states (`TaskState`). */
		states?: string[];
		/** The view spans repositories: offer the repository filter. */
		withRepos?: boolean;
		onchange?: () => void;
	} = $props();

	const repoOptions = $derived.by((): Facet[] => {
		const counts: Record<string, number> = {};
		for (const f of facts) counts[f.repo] = (counts[f.repo] ?? 0) + 1;
		// NOTE: a chosen repository whose last worktree went stays listed, so it can be unchosen
		for (const repo of repos) counts[repo] ??= 0;
		return Object.entries(counts)
			.sort(([a], [b]) => a.localeCompare(b))
			.map(([value, count]) => ({ value, label: value, count }));
	});
	const stateOptions = $derived(
		TASK_STATES.map((s): Facet => ({
			...s,
			count: facts.filter((f) => f.states.includes(s.value)).length
		})).filter((s) => s.count || states.includes(s.value))
	);
</script>

{#if withRepos && repoOptions.length > 1}
	<FacetFilter
		label="Repository"
		options={repoOptions}
		bind:value={repos}
		{onchange}
		testid="facet-repo"
	/>
{/if}
<FacetFilter
	label="State"
	options={stateOptions}
	bind:value={states}
	{onchange}
	testid="facet-state"
/>
