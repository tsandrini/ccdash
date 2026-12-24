<script lang="ts">
	// The exchanges (your prompt or a background task's notification,
	// grouped steps, Claude's text, subagents, compactions), a card where a
	// call made or removed a worktree, messages between sessions at their
	// time, and the live block for what is happening now.
	import { onDestroy } from 'svelte';
	import EyeOffIcon from '@lucide/svelte/icons/eye-off';
	import type { Item, Session } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { parse } from '#lib/attachments.svelte.js';
	import { access } from '#lib/access.svelte.js';
	import { fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { provideMedia } from '#lib/media.svelte.js';
	import { usePromptFiles } from '#lib/prompt-files.svelte.js';
	import { pane } from '#lib/pane.svelte.js';
	import { isShowing, seenIn } from '#lib/seen.js';
	import { busy, label, notice } from '#lib/session.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { eventName, eventWorktree, worktreeEvent, type WorktreeEvent } from '#lib/worktrees.js';
	import Lightbox from '#lib/components/app/Lightbox.svelte';
	import WorktreeCard from '#lib/components/worktrees/WorktreeCard.svelte';
	import Attachments from './Attachments.svelte';
	import ConvItem from './ConvItem.svelte';
	import LiveBlock from './LiveBlock.svelte';
	import MessageItem from './MessageItem.svelte';
	import PlainText from './PlainText.svelte';
	import SeenPictures from './SeenPictures.svelte';
	import Steps from './Steps.svelte';
	import TaskNote from './TaskNote.svelte';
	import type { Convo } from './convo.svelte.js';

	const MESSAGE_SLACK_MS = 3000;
	const GROUPED = new Set(['tool', 'permission', 'answered', 'task']);

	let { convo, session: s }: { convo: Convo; session: Session } = $props();

	const store = useWorktrees();

	const media = provideMedia();
	const prompt = usePromptFiles();
	let viewer = $state<Lightbox>();
	media.open = (id, click) => viewer?.open(id, click);
	onDestroy(() => media.destroy());
	const files = $derived(Boolean(live.hub?.features.attachments) && access.can('attachments:read'));
	/** The chat's pictures and videos from Claude, in its order. */
	const shown = $derived(
		media.among(
			convo.exchanges.flatMap((ex) =>
				ex.items.flatMap((it) =>
					it.kind === 'shown' ? [it.file] : it.kind === 'tool' ? seenIn([it]).map((p) => p.id) : []
				)
			)
		)
	);

	type Part =
		| { kind: 'steps'; key: string; items: Item[]; omitted: number }
		| { kind: 'worktree'; key: string; item: Item; event: WorktreeEvent }
		| { kind: 'item'; key: string; item: Item };

	/** Steps grouped into runs between Claude's messages; a call that made
	 * or removed a worktree stands between them as a card, and one that
	 * showed a file is left to the file's own. */
	function parts(items: Item[], omitted: number): Part[] {
		const out: Part[] = [];
		let run: Item[] = [];
		let left = omitted;
		const flush = () => {
			if (!run.length) return;
			out.push({ kind: 'steps', key: `s${run[0].id}`, items: run, omitted: left });
			run = [];
			left = 0;
		};
		for (const item of items) {
			if (isShowing(item)) continue;
			const event = item.kind === 'tool' ? worktreeEvent(item) : null;
			if (event) {
				flush();
				out.push({ kind: 'worktree', key: `w${item.id}`, item, event });
				continue;
			}
			if (GROUPED.has(item.kind)) {
				run.push(item);
				continue;
			}
			flush();
			out.push({ kind: 'item', key: `i${item.id}`, item });
		}
		flush();
		return out;
	}

	/** Loaded messages in timeline order: sent ones when sent, received ones when delivered. */
	const queue = $derived(
		convo.messages
			.filter((m) => m.from_session === s.id || m.delivered_at !== null)
			.map((m) => ({ at: m.from_session === s.id ? m.sent_at : m.delivered_at!, m }))
			.sort((a, b) => a.at - b.at)
	);

	type Row =
		| { kind: 'message'; key: string; at: number; m: (typeof queue)[number]['m'] }
		| { kind: 'exchange'; key: string; at: number; ex: Convo['exchanges'][number] };

	// NOTE: a message delivered at a prompt lands a moment after it
	const rows = $derived.by(() => {
		const out: Row[] = [];
		let next = 0;
		const flushBefore = (t: number) => {
			while (next < queue.length && queue[next].at <= t + MESSAGE_SLACK_MS) {
				const q = queue[next++];
				out.push({ kind: 'message', key: `m${q.m.id}`, at: q.at, m: q.m });
			}
		};
		for (const ex of convo.exchanges) {
			flushBefore(ex.at);
			out.push({ kind: 'exchange', key: `e${ex.id}`, at: ex.at, ex });
		}
		flushBefore(Infinity);
		return out;
	});

	const lastReply = $derived(convo.lastReplyId);
	const messageShown = $derived(
		Boolean(
			s.message &&
			convo.exchanges[convo.exchanges.length - 1]?.items.some(
				(it) => it.kind === 'message' && it.at >= s.message!.at
			)
		)
	);
	const lastExchange = $derived(convo.exchanges[convo.exchanges.length - 1]?.id);
</script>

<div class="flex flex-col gap-3">
	{#if s.private_chat}
		<p
			class="flex items-start gap-2 rounded-lg border border-warning/50 bg-warning/10 px-3 py-2 text-sm"
			data-testid="private-chat-note"
		>
			<EyeOffIcon class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
			{#if s.activity === 'gone'}
				<span>This private chat ended: nothing of it was kept but its cost and tokens.</span>
			{:else}
				<span>
					<strong class="font-medium">Private chat.</strong> The hub holds it in memory only; when
					it ends, its conversation, prompts and files are deleted from the hub and from {s.host}.
					Not deleted: the files it changes, Claude Code's counters in
					<code class="font-mono">~/.claude.json</code>, and what Anthropic keeps.
				</span>
			{/if}
		</p>
	{/if}
	{#if convo.more}
		<div class="text-center">
			<Button
				variant="outline"
				size="sm"
				disabled={convo.loading}
				onclick={() => convo.load('older')}>Show earlier messages</Button
			>
		</div>
	{/if}
	{#if convo.loaded && convo.textsGone}
		<p class="text-center text-sm text-muted-foreground" data-testid="texts-gone">
			{convo.exchanges.length ? 'What was said before this' : 'What was said in this session'} is no longer
			kept: the hub keeps texts for a set time (<code class="font-mono">store.text_days</code>),
			their numbers for longer.
			<a class="underline underline-offset-2" href="/sessions/past">Past sessions</a> may still have the
			transcript.
		</p>
	{:else if convo.loaded && !convo.exchanges.length && s.hooked}
		<p class="text-center text-sm text-muted-foreground">No messages yet.</p>
	{/if}
	{#each rows as row (row.key)}
		{#if row.kind === 'message'}
			<MessageItem message={row.m} session={s} />
		{:else}
			{@const ex = row.ex}
			<section class="flex flex-col gap-2">
				{#if ex.prompt !== null}
					{@const said = parse(ex.prompt)}
					<div class="flex flex-col items-end gap-1">
						{#if said.text}
							<div
								class="max-w-[90%] rounded-lg bg-primary px-3 py-2 text-sm whitespace-pre-wrap text-primary-foreground"
							>
								<PlainText text={said.text} />
							</div>
						{/if}
						{#if said.ids.length}
							<Attachments ids={said.ids} failed={said.failed} made={said.made} align="end" />
						{/if}
						<time class="text-xs text-muted-foreground"
							>{fmtStamp(ex.at)}{ex.via === 'ccdash' ? ' · sent from ccdash' : ''}</time
						>
					</div>
				{:else}
					{@const n = notice(ex)}
					{#if n}<TaskNote notice={n} at={ex.at} />{/if}
				{/if}
				{#each parts(ex.items, ex.omitted) as part, i (part.key)}
					{#if part.kind === 'steps'}
						<Steps
							items={part.items}
							omitted={part.omitted}
							open={ex.id === lastExchange &&
								busy(s) &&
								i === parts(ex.items, ex.omitted).length - 1}
						/>
						{#if files}<SeenPictures items={part.items} />{/if}
					{:else if part.kind === 'worktree'}
						<WorktreeCard
							event={part.event}
							at={part.item.at}
							worktree={eventWorktree(
								part.event,
								part.item.at,
								ex.session ?? s.id,
								s.host,
								store.copies
							)}
							name={eventName(part.event, store.copies, s.project)}
							onopen={(w) => pane.show(s.id, 'changes', w.path)}
						/>
					{:else}
						<ConvItem item={part.item} isLastReply={part.item.id === lastReply} own={label(s)} />
					{/if}
				{/each}
			</section>
		{/if}
	{/each}
	{#if s.activity !== 'gone' && s.inbox?.length}
		{#each s.inbox as m (m.id)}
			<MessageItem message={m} session={s} pending />
		{/each}
	{/if}
	<LiveBlock session={s} {messageShown} />
</div>

<Lightbox
	bind:this={viewer}
	items={shown}
	anchor={(id) => document.getElementById(`media-${id}`)}
	onstill={prompt?.take}
/>
