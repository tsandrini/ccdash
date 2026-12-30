<script lang="ts">
	// A remark of yours: still to be sent, sent, or sent and its lines
	// changed since, which mostly means that it was dealt with.
	import CheckIcon from '@lucide/svelte/icons/check';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import { Button } from '#lib/components/ui/button/index.js';
	import { fmtDuration } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { Review } from '#lib/review.svelte.js';
	import type { Remark } from '#lib/review.js';
	import { parse } from '#lib/attachments.svelte.js';
	import Attachments from '#lib/components/session/Attachments.svelte';
	import PlainText from '#lib/components/session/PlainText.svelte';
	import RemarkBox from './RemarkBox.svelte';

	let {
		remark: r,
		review,
		moved = false
	}: {
		remark: Remark;
		review: Review;
		/** Its lines are not there any more as they were. */
		moved?: boolean;
	} = $props();

	let editing = $state(false);
	const said = $derived(parse(r.text));
	const ago = $derived(r.sent ? fmtDuration(Math.max(0, live.now - live.skew - r.sent)) : '');
</script>

{#if editing}
	<RemarkBox
		text={r.text}
		about="Your remark"
		onsay={(text) => {
			review.change(r.id, { text });
			editing = false;
		}}
		oncancel={() => (editing = false)}
	/>
{:else}
	<div
		class="soft-in group/remark rounded-lg border px-2.5 py-1.5 font-sans text-sm {r.sent
			? 'border-dashed bg-background/70'
			: 'border-ring/50 bg-background shadow-xs'}"
		data-testid="remark"
		data-sent={r.sent !== null}
		data-moved={moved}
	>
		{#if moved && r.line !== null}
			<p class="mb-1 flex items-center gap-1.5 text-xs text-your-turn">
				<CheckIcon class="size-3" /> The lines you meant were changed{r.sent ? '' : ' meanwhile'}
			</p>
			<pre
				class="mb-1 max-h-16 overflow-hidden border-l-2 pl-2 font-mono text-xs whitespace-pre-wrap text-muted-foreground line-through decoration-muted-foreground/40">{r.code}</pre>
		{/if}
		<div class="flex items-start gap-2">
			<div class="flex min-w-0 flex-1 flex-col gap-1.5">
				{#if said.text}<p class="break-words whitespace-pre-wrap">
						<PlainText text={said.text} />
					</p>{/if}
				{#if said.ids.length}<Attachments ids={said.ids} />{/if}
			</div>
			<span class="flex shrink-0 items-center">
				{#if r.sent}
					<span class="mr-1 text-xs text-muted-foreground">sent {ago} ago</span>
					<Button
						variant="ghost"
						size="xs"
						title="It goes with your next remarks again"
						onclick={() => review.change(r.id, { sent: null })}>Ask again</Button
					>
					<Button
						variant="ghost"
						size="icon-xs"
						aria-label="Settled"
						title="Settled: take it away"
						onclick={() => review.drop(r.id)}><CheckIcon /></Button
					>
				{:else}
					<Button
						variant="ghost"
						size="icon-xs"
						aria-label="Change it"
						title="Change it"
						onclick={() => (editing = true)}><PencilIcon /></Button
					>
					<Button
						variant="ghost"
						size="icon-xs"
						aria-label="Take it back"
						title="Take it back"
						onclick={() => review.drop(r.id)}><Trash2Icon /></Button
					>
				{/if}
			</span>
		</div>
	</div>
{/if}
