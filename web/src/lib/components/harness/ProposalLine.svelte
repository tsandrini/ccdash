<script lang="ts">
	// Where a session's chat proposed an instruction or a skill: what, why,
	// and what became of it, with the way to its page. While it waits, the
	// card above the message box has the answer to give.
	import ScrollTextIcon from '@lucide/svelte/icons/scroll-text';
	import { access } from '#lib/access.svelte.js';
	import { fmtStamp } from '#lib/format.js';
	import { KIND_LABEL } from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';
	import { proposals } from '#lib/proposals.svelte.js';
	import { becameOf, type ProposalItem } from '#lib/proposals.js';
	import { cn } from '#lib/utils.js';

	let { item }: { item: ProposalItem } = $props();

	$effect(() => proposals.want(item.entry));
	const view = $derived(proposals.view(item.entry));
	const became = $derived(view === undefined ? null : becameOf(item, view));
	const href = $derived(
		`/harness/${item.entry}${became?.state === 'waiting' ? '?tab=drafts' : became?.version ? `?version=${became.version}` : ''}`
	);
	const DOT = {
		waiting: 'bg-warning',
		published: 'bg-good',
		rejected: 'bg-critical',
		withdrawn: 'bg-muted-foreground/50',
		replaced: 'bg-muted-foreground/50',
		gone: 'bg-muted-foreground/50'
	};
</script>

<div class="flex flex-col items-start gap-1" data-testid="proposal-line">
	<span class="flex items-center gap-1 text-xs text-muted-foreground">
		<ScrollTextIcon class="size-3.5" aria-hidden="true" />
		Proposed {item.entry_kind === 'skill' ? 'a skill' : 'an instruction'} · {fmtStamp(item.at)}
	</span>
	<a
		{href}
		class="flex max-w-[90%] flex-col gap-1 rounded-lg border bg-card px-3 py-2 text-sm hover:bg-accent/40"
	>
		<span class="flex flex-wrap items-center gap-x-3 gap-y-1">
			<span class="font-mono font-medium">{item.name}</span>
			<span class="text-xs text-muted-foreground"
				>{KIND_LABEL[item.entry_kind]} · {item.workspace === null
					? 'Every workspace'
					: live.wsName(item.workspace)}</span
			>
			{#if became}
				<span
					class="flex items-center gap-1.5 text-xs"
					data-testid="proposal-became"
					data-state={became.state}
				>
					<span class={cn('size-2 rounded-full', DOT[became.state])} aria-hidden="true"></span>
					{became.state === 'gone' && item.workspace === null && access.limited
						? 'for every workspace: out of this key’s sight'
						: became.says}
				</span>
			{:else if !access.can('harness:read')}
				<span class="text-xs text-muted-foreground">this key does not read what became of it</span>
			{/if}
		</span>
		{#if became?.why}<span class="text-xs text-muted-foreground">{became.why}</span>{/if}
	</a>
</div>
