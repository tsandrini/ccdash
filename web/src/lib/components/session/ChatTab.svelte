<script lang="ts">
	// The exchanges (your prompt or a background task's notification,
	// grouped steps, Claude's text, subagents, compactions), a card where a
	// call made or removed a worktree, messages between sessions at their
	// time, and the live block for what is happening now.
	import EyeOffIcon from '@lucide/svelte/icons/eye-off';
	import type { Item, Session } from '#lib/api/types.js';
	import { parse } from '#lib/attachments.svelte.js';
	import { access } from '#lib/access.svelte.js';
	import { parts } from '#lib/chat-parts.js';
	import { fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { useMedia } from '#lib/media.svelte.js';
	import { usePromptFiles } from '#lib/prompt-files.svelte.js';
	import { pane } from '#lib/pane.svelte.js';
	import { seenIn } from '#lib/seen.js';
	import { busy, label, notice } from '#lib/session.js';
	import { begun, endings } from '#lib/ended.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { eventName, eventWorktree, worktreeEvent } from '#lib/worktrees.js';
	import Lightbox from '#lib/components/app/Lightbox.svelte';
	import WorktreeCard from '#lib/components/worktrees/WorktreeCard.svelte';
	import AgentCards from './AgentCards.svelte';
	import Attachments from './Attachments.svelte';
	import ConvItem from './ConvItem.svelte';
	import Earlier from './Earlier.svelte';
	import LiveBlock from './LiveBlock.svelte';
	import MessageItem from './MessageItem.svelte';
	import { openReview } from '#lib/open-review.js';
	import { takeReviews } from '#lib/review-message.js';
	import PlainText from './PlainText.svelte';
	import ReviewCard from './ReviewCard.svelte';
	import SeenPictures from './SeenPictures.svelte';
	import Steps from './Steps.svelte';
	import StepLines from './StepLines.svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { layout } from '#lib/layout.svelte.js';
	import { textMenu } from '#lib/step-menu.js';
	import TaskNote from './TaskNote.svelte';
	import type { Convo } from './convo.svelte.js';

	const MESSAGE_SLACK_MS = 3000;

	let { convo, session: s }: { convo: Convo; session: Session } = $props();

	const store = useWorktrees();

	const media = useMedia();
	const prompt = usePromptFiles();
	let viewer = $state<Lightbox>();
	media.viewer = (id, click) => viewer?.open(id, click);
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

	/** What a call did to a worktree. */
	const eventOf = (item: Item) => (item.kind === 'tool' ? worktreeEvent(item) : null);

	/** Loaded messages in timeline order: sent ones when sent, received ones when delivered. */
	const queue = $derived(
		convo.messages
			.filter((m) => m.from_session === s.id || m.delivered_at !== null)
			.map((m) => ({ at: m.from_session === s.id ? m.sent_at : m.delivered_at!, m }))
			.sort((a, b) => a.at - b.at)
	);

	/** What was left for a session that ended before it could be told. */
	const lost = $derived(
		convo.messages.filter((m) => m.from_session !== s.id && m.delivered_at === null)
	);

	type Row =
		| { kind: 'message'; key: string; at: number; m: (typeof queue)[number]['m'] }
		| { kind: 'exchange'; key: string; at: number; ex: Convo['exchanges'][number] };

	// NOTE: a message delivered at a prompt lands a moment after it
	const rows = $derived.by(() => {
		const out: Row[] = [];
		// NOTE: one from before what is loaded has its place there, and comes with it
		const from = convo.more ? (convo.exchanges[0]?.at ?? 0) - MESSAGE_SLACK_MS : -Infinity;
		let next = queue.findIndex((q) => q.at >= from);
		if (next < 0) next = queue.length;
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
	const started = $derived(begun(convo.exchanges));
	const ended = $derived(endings(convo.exchanges, started));
	const messageShown = $derived(
		Boolean(
			s.message &&
			convo.exchanges[convo.exchanges.length - 1]?.items.some(
				(it) => it.kind === 'message' && it.at >= s.message!.at
			)
		)
	);
	/** What comes from now on comes softly; what was there is just there. */
	let settled = $state(false);
	$effect(() => {
		settled = false;
		if (!convo.loaded) return;
		const timer = setTimeout(() => (settled = true), 600);
		return () => clearTimeout(timer);
	});
	const lastExchange = $derived(convo.exchanges[convo.exchanges.length - 1]?.id);
</script>

<div class="flex flex-col gap-3" data-chat data-settled={settled || undefined}>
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
	<Earlier {convo} />
	{#if convo.loaded && convo.textsGone}
		<p class="text-center text-sm text-muted-foreground" data-testid="texts-gone">
			{convo.exchanges.length ? 'What was said before this' : 'What was said in this session'} is no longer
			kept: the hub keeps texts for a set time (<code class="font-mono">store.text_days</code>),
			their numbers for longer. Resumed, the session still knows it from its transcript.
		</p>
	{:else if convo.loaded && !convo.exchanges.length && s.activity === 'gone' && !s.hooked}
		<p class="text-center text-sm text-muted-foreground" data-testid="not-recorded">
			The hub did not see this session run. It reads the chat from the transcript a day after its
			last line; resumed, the session goes on from there at once.
		</p>
	{:else if convo.loaded && !convo.exchanges.length && s.hooked}
		<p class="text-center text-sm text-muted-foreground">No messages yet.</p>
	{/if}
	{#each rows as row (row.key)}
		{#if row.kind === 'message'}
			<MessageItem message={row.m} session={s} />
		{:else}
			{@const ex = row.ex}
			{@const shownParts = parts(ex.items, ex.omitted, eventOf)}
			{@const newest = shownParts.findLastIndex((p) => p.kind !== 'agents')}
			<section class="flex flex-col gap-2" id="ex-{ex.id}" data-ex={ex.at}>
				{#if ex.prompt !== null}
					{@const cut = takeReviews(ex.prompt)}
					{@const said = parse(cut.text)}
					<div class="flex flex-col items-end gap-1">
						{#if said.text}
							<div
								{@attach contextMenu(() => textMenu(() => said.text, String(ex.at), true))}
								data-mine
								class="max-w-[90%] rounded-lg bg-primary px-3 py-2 text-sm whitespace-pre-wrap text-primary-foreground"
							>
								<PlainText text={said.text} />
							</div>
						{/if}
						{#if said.ids.length}
							<Attachments ids={said.ids} failed={said.failed} made={said.made} align="end" />
						{/if}
						{#each cut.reviews as r, i (i)}
							<ReviewCard
								review={r}
								onopen={r.path
									? (at) => openReview(s.id, { host: s.host, path: r.path }, at)
									: undefined}
							/>
						{/each}
						<time class="text-xs text-muted-foreground"
							>{fmtStamp(ex.at)}{ex.via === 'ccdash' ? ' · sent from ccdash' : ''}</time
						>
					</div>
				{:else}
					{@const n = notice(ex)}
					{#if n}<TaskNote notice={n} at={ex.at} began={started.get(ex.id)} />{/if}
				{/if}
				{#each shownParts as part, i (part.key)}
					{#if part.kind === 'steps' && layout.now.steps !== 'classic'}
						<StepLines
							items={part.items}
							omitted={part.omitted}
							open={ex.id === lastExchange && busy(s) && i === newest}
							workspace={s.workspace}
							{ended}
						/>
						{#if files}<SeenPictures items={part.items} />{/if}
					{:else if part.kind === 'steps'}
						<Steps
							items={part.items}
							omitted={part.omitted}
							open={ex.id === lastExchange && busy(s) && i === newest}
						/>
						{#if files}<SeenPictures items={part.items} />{/if}
					{:else if part.kind === 'agents'}
						<AgentCards items={part.items} session={s.id} />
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
						{@const it = part.item}
						<div
							id="it-{it.id}"
							{@attach contextMenu(() =>
								it.kind === 'reply' || it.kind === 'message'
									? textMenu(
											() => document.getElementById(`it-${it.id}`)?.innerText ?? '',
											String(it.at),
											false
										)
									: null
							)}
						>
							<ConvItem item={it} isLastReply={it.id === lastReply} own={label(s)} />
						</div>
					{/if}
				{/each}
			</section>
		{/if}
	{/each}
	{#if s.activity !== 'gone' && s.inbox?.length}
		{#each s.inbox as m (m.id)}
			<MessageItem message={m} session={s} pending />
		{/each}
	{:else if s.activity === 'gone'}
		{#each lost as m (m.id)}
			<MessageItem message={m} session={s} />
		{/each}
	{/if}
	<LiveBlock session={s} {messageShown} />
</div>

<Lightbox
	bind:this={viewer}
	items={media.list?.() ?? shown}
	anchor={(id) => document.getElementById(`${media.list ? 'file' : 'media'}-${id}`)}
	onstill={prompt?.take}
/>
