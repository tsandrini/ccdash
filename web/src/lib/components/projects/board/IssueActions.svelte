<script lang="ts">
	// What is done most with an issue, there when the pointer is on it.
	import CheckIcon from '@lucide/svelte/icons/check';
	import PlayIcon from '@lucide/svelte/icons/play';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import type { Issue } from '#lib/api/types.js';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { changeIssue, issueMenu, noHost, workOn } from '#lib/issue-menu.js';
	import { told } from '#lib/told.svelte.js';

	let { ws, issue }: { ws: string; issue: Issue } = $props();

	const closed = $derived(issue.status === 'archived');
	let busy = $state(false);

	async function toggle() {
		busy = true;
		const open = !closed;
		const done = await changeIssue(ws, issue, { status: open ? 'closed' : 'open' });
		busy = false;
		if (done) told.done(open ? 'Closed' : 'Open again');
	}
</script>

<span class="flex items-center gap-0.5" data-still>
	{#if !closed && !issue.working}
		<Button
			variant="ghost"
			size="icon-xs"
			needs="sessions:launch"
			disabled={Boolean(noHost())}
			aria-label="Work on {issue.title}"
			title={noHost() ?? 'Start a session on this'}
			onclick={() => workOn(ws, issue)}><PlayIcon /></Button
		>
	{/if}
	<Button
		variant="ghost"
		size="icon-xs"
		needs="notes:write"
		disabled={busy}
		aria-label="{closed ? 'Reopen' : 'Close'} {issue.title}"
		title={closed ? 'Reopen' : 'Close'}
		onclick={toggle}
		>{#if closed}<RotateCcwIcon />{:else}<CheckIcon />{/if}</Button
	>
	<MoreButton label="Actions for {issue.title}" menu={() => issueMenu(ws, issue)} />
</span>
