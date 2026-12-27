<script lang="ts">
	// The Agents tab of the side pane: what worked for the session since your
	// last prompt, or one subagent of it that is looked into.
	import type { PaneProps } from '#lib/pane.svelte.js';
	import { useRun } from '#lib/agent-run.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { under } from '#lib/side-rows.js';
	import AgentHead from '../AgentHead.svelte';
	import AgentRunView from '../AgentRunView.svelte';
	import Lanes from '../Lanes.svelte';

	let { session: s, target }: PaneProps = $props();

	const kids = $derived(under(s, live.list));
	const seen = useRun(
		() => s,
		() => target
	);
</script>

{#if target}
	<div class="sticky -top-3 z-10 -mx-3 -mt-3 mb-3 border-b bg-background px-3 py-2">
		<!-- NOTE: on a phone the pane is the whole page already -->
		<AgentHead session={s} agent={target} {seen} larger={!shell.phone} />
	</div>
	{#key target}<AgentRunView session={s} agent={target} {seen} />{/key}
{:else if kids.length}
	<Lanes {kids} />
{:else}
	<p class="py-4 text-center text-sm text-muted-foreground">
		No agent has worked for this session since your last prompt.
	</p>
{/if}
