<script lang="ts">
	// Text for the session: Send starts a turn through the channel, or wakes
	// a sleeping session with it; Next prompt leaves it as context for the
	// next prompt (also for sessions without the channel); Stop interrupts a
	// turn, so the correction typed next is what Claude reads. Quick replies
	// send at once; the field (its menu, the formatting bar, the history,
	// vim keys, its shortcuts) is `PromptField`. The draft lives on
	// the hub (`drafts.ts`): it survives reloads and follows the owner from
	// the phone to the desk, and Edit in the editor opens it on a
	// machine. `i` anywhere on the page goes back to the field, as Esc left it.
	// A token that may not reply can still write here: the text stays on
	// its device, nothing of it is sent, and the field says why.
	import { access } from '#lib/access.svelte.js';
	import OctagonXIcon from '@lucide/svelte/icons/octagon-x';
	import { Unauthorized } from '#lib/api/client.js';
	import {
		cancelEdit,
		editDraft,
		fetchPrompts,
		interruptSession,
		messageTo,
		replyTo,
		type Session
	} from '#lib/api/index.js';
	import { Tray, TRAY_MAX } from '#lib/attachments.svelte.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import {
		clearDraft,
		editHostFor,
		flushDraft,
		initialDraft,
		markSynced,
		noteDraft,
		remoteDraft,
		sessionDraft
	} from '#lib/drafts.js';
	import { live } from '#lib/live/store.svelte.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { usePromptFiles } from '#lib/prompt-files.svelte.js';
	import { busy as working, movingNote } from '#lib/session.js';
	import ChevronUpIcon from '@lucide/svelte/icons/chevron-up';
	import NotebookPenIcon from '@lucide/svelte/icons/notebook-pen';
	import SendIcon from '@lucide/svelte/icons/send';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { compose } from '#lib/find.svelte.js';
	import { layout } from '#lib/layout.svelte.js';
	import ReviewChip from '#lib/components/worktrees/review/ReviewChip.svelte';
	import { openReview } from '#lib/open-review.js';
	import { wordsOf } from '#lib/review-message.js';
	import { reviewOf } from '#lib/review.svelte.js';
	import { told } from '#lib/told.svelte.js';
	import { sessionWorktrees } from '#lib/worktrees.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { untrack } from 'svelte';
	import PromptField, { MAX_CHARS } from './PromptField.svelte';

	let { session: s, onsent }: { session: Session; onsent?: (kind: 'reply' | 'message') => void } =
		$props();

	// NOTE: fixed: the field of one session never writes under another's key
	// svelte-ignore state_referenced_locally
	const key = sessionDraft(s.id);
	let text = $state(initialDraft(key));
	// svelte-ignore state_referenced_locally
	const tray = new Tray(s.id, key);
	/** The hub keeps attachments and the session's machine fetches them. */
	const canAttach = $derived(
		Boolean(live.hub?.features.attachments) &&
			live.features(s.host).attachments &&
			access.can('attachments:write')
	);
	// Your remarks on the worktrees it works in, which go along.
	const store = useWorktrees();
	const reviews = $derived(
		sessionWorktrees(s, store.copies)
			.map((copy) => ({ copy, review: reviewOf(copy.host, copy.path) }))
			.filter(({ review }) => review.session === s.id && review.open.length > 0)
	);
	const going = $derived(reviews.filter(({ review }) => review.goes));
	/** What they take of the message at least: with no code quoted. */
	const carries = $derived(
		going.reduce((n, { copy, review }) => n + review.message(copy.name, 0).length + 2, 0)
	);
	const empty = $derived(!text.trim() && !(canAttach && tray.ids.length) && !going.length);
	let field = $state<PromptField | null>(null);
	let busy = $state(false);
	let error = $state('');

	const moving = $derived(movingNote(s));
	const canReply = $derived((s.channel || s.asleep) && s.activity !== 'gone' && !moving);
	const mayReply = $derived(access.can('sessions:reply'));
	const canStop = $derived(working(s) && s.hooked && live.connected(s.host));
	const draft = $derived(live.drafts.get(key));
	const editHost = $derived(editHostFor(s.host));
	let stopping = $state(false);

	$effect(() => {
		noteDraft(key, text);
	});

	// a video's still, from the chat above, goes to the files of this message
	const prompt = usePromptFiles();
	$effect(() => {
		if (!prompt || !canAttach || draft?.editing) return;
		prompt.take = (file) => {
			if (tray.items.length >= TRAY_MAX) return `A message carries at most ${TRAY_MAX} files.`;
			tray.add([file]);
			return null;
		};
		return () => (prompt.take = null);
	});

	// what the hub says (another device, an editor) lands unless typed over
	$effect(() => {
		const adopted = remoteDraft(key);
		if (adopted !== null) text = adopted;
	});

	$effect(() => compose.field(s.id));
	// what the chat's context menus put here
	$effect(() => {
		if (!compose.text) return;
		const add = compose.text;
		compose.text = '';
		text = text.trim() ? `${text.trimEnd()}\n\n${add}` : add;
		requestAnimationFrame(() => field?.focus());
	});

	$effect(() => {
		if (!compose.wanted) return;
		compose.wanted = false;
		requestAnimationFrame(() => field?.focus());
	});
	// the review sends itself: the text in the field stays
	$effect(() => {
		const name = compose.review;
		if (!name) return;
		compose.review = null;
		untrack(() => void submit(canReply ? 'reply' : 'message', 'review', name));
	});

	/** Reviews as they go, measured against their files as they are now. */
	async function reviewed(
		those: typeof reviews,
		room: number
	): Promise<{ text: string; ids: string[][] }> {
		await Promise.all(those.map(({ review }) => review.read()));
		const ids = those.map(({ review }) => review.open.map((r) => r.id));
		for (const quoted of [8, 2, 0]) {
			const parts = those.map(({ copy, review }) => review.message(copy.name, quoted));
			const whole = parts.join('\n\n');
			if (whole.length <= room) return { text: whole, ids };
		}
		throw new Error(
			`Together that is more than one message holds (${MAX_CHARS.toLocaleString('en')} characters). Hold the remarks back, or send them by themselves.`
		);
	}

	async function stop() {
		if (stopping || s.interrupting || !access.can('sessions:stop')) return;
		stopping = true;
		error = '';
		try {
			live.put((await interruptSession(s.id)).session);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			stopping = false;
		}
	}

	function quickReply(index: number) {
		const q = prefs.quick[index];
		if (!q || busy || !mayReply) return;
		text = q;
		submit(canReply ? 'reply' : 'message', 'text');
	}

	function onwindowkey(event: KeyboardEvent) {
		if (event.key !== 'i' || event.ctrlKey || event.metaKey || event.altKey) return;
		const target = event.target as HTMLElement;
		if (target.closest('input, textarea, select, [contenteditable], [role=dialog]')) return;
		event.preventDefault();
		field?.focus();
	}

	/** The session's newest prompts, then the workspace's. */
	async function prompts() {
		const limit = 50;
		const pages = await Promise.all([
			fetchPrompts({ session: s.id, limit }),
			...(s.workspace ? [fetchPrompts({ workspace: s.workspace, limit })] : [])
		]);
		return wordsOf(pages.flatMap((page) => page.items));
	}

	/**
	 * @param what - The text and all that goes with it; the text alone (a
	 *   quick reply, tapped without a look at the rest); or a review alone.
	 * @param only - The worktree whose review goes alone (`host:path`).
	 */
	async function submit(
		kind: 'reply' | 'message',
		what: 'all' | 'text' | 'review' = 'all',
		only = ''
	) {
		const words = what === 'review' ? '' : canAttach ? tray.compose(text) : text.trim();
		const those =
			what === 'review'
				? reviews.filter(({ review }) => review.name === only)
				: what === 'all'
					? going
					: [];
		if ((!words && !those.length) || busy || !mayReply) return;
		if (what !== 'review' && (tray.busy || draft?.editing)) return;
		// NOTE: the field goes read-only while busy and loses focus; it gets it back
		// where it had it (not on a phone that tapped the button)
		const refocus = field?.hasFocus() ?? false;
		busy = true;
		error = '';
		try {
			const review = those.length ? await reviewed(those, MAX_CHARS - words.length - 2) : null;
			const body = [words, review?.text].filter(Boolean).join('\n\n');
			if (kind === 'reply') live.put((await replyTo(s.id, body)).session);
			else await messageTo(s.id, body);
			if (review) those.forEach(({ review: r }, i) => r.sent(review.ids[i]));
			if (what === 'review')
				told.done(
					kind === 'reply' ? 'Your remarks went to Claude' : 'Your remarks go with its next prompt'
				);
			else {
				text = '';
				tray.clear();
				clearDraft(key);
				if (words) field?.remember(words);
			}
			onsent?.(kind);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
			if (what === 'review' && error) told.say(error, true);
		} finally {
			busy = false;
			if (refocus) requestAnimationFrame(() => field?.focus());
		}
	}

	async function edit() {
		if (!editHost || busy || !mayReply) return;
		error = '';
		try {
			// NOTE: a write still on its way would be refused once the editor has it
			await flushDraft(key);
			const sent = text;
			const { draft } = await editDraft(key, editHost, sent);
			markSynced(key, sent);
			live.putDraft(draft);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	async function cancel() {
		error = '';
		try {
			live.putDraft((await cancelEdit(key)).draft);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}
</script>

<svelte:window onkeydown={onwindowkey} />

{#snippet carried()}
	<div class="flex flex-wrap gap-1.5">
		{#each reviews as { copy, review } (review.name)}
			<ReviewChip
				{review}
				name={copy.name}
				stamp="{copy.changed}:{copy.untracked}:{copy.ahead}:{copy.changed_at}"
				onopen={(at) => openReview(s.id, copy, at)}
			/>
		{/each}
	</div>
{/snippet}

<div class="flex flex-col gap-1.5">
	{#if prefs.quick.length}
		<div class="flex gap-1.5 overflow-x-auto pb-0.5">
			{#each prefs.quick as q, i (q)}
				<Button
					variant="outline"
					size="xs"
					class="shrink-0"
					disabled={busy || Boolean(draft?.editing)}
					needs="sessions:reply"
					title={i < 9 ? `Ctrl Shift ${i + 1}` : undefined}
					onclick={() => quickReply(i)}>{q}</Button
				>
			{/each}
		</div>
	{/if}
	<PromptField
		bind:this={field}
		bind:text
		{prompts}
		historyNote={s.workspace ? "The workspace's prompts." : "This session's prompts."}
		session={s.id}
		host={s.host}
		workspace={s.workspace}
		placeholder={access.why('sessions:reply') ??
			(moving
				? 'On its way: a reply can go once it is there'
				: s.asleep
					? 'Message Claude… (wakes the session)'
					: canReply
						? 'Message Claude…'
						: 'Note for the next prompt…')}
		label="Message to Claude"
		disabled={busy}
		editing={draft?.editing ?? null}
		tray={canAttach ? tray : null}
		{editHost}
		notice={draft?.notice ?? null}
		onsubmit={() => submit(canReply ? 'reply' : 'message')}
		onalternate={canReply ? () => submit('message') : undefined}
		onquick={quickReply}
		onstop={canStop ? stop : undefined}
		onedit={edit}
		oncanceledit={cancel}
		onsave={() => flushDraft(key)}
		carried={reviews.length ? carried : undefined}
		{carries}
	>
		{#snippet actions()}
			{#if canStop}
				<Button
					type="button"
					size="sm"
					variant="outline"
					class="text-critical"
					disabled={stopping || Boolean(s.interrupting)}
					needs="sessions:stop"
					title={s.interrupting
						? 'Asked already: Claude stops at its next step'
						: 'Interrupt the turn: Claude stops at its next step, then reads what you send'}
					aria-label="Stop"
					onclick={stop}><OctagonXIcon /> <span class="max-sm:hidden">Stop</span></Button
				>
			{/if}
			{#if layout.now.send === 'split'}
				{@const off = busy || tray.busy || empty || Boolean(draft?.editing)}
				<span class="inline-flex">
					<Button
						type="button"
						size="sm"
						class={canReply ? 'rounded-r-none' : ''}
						disabled={off}
						needs="sessions:reply"
						title={canReply
							? 'Send (Ctrl Enter)'
							: 'Claude reads it with your next prompt in the terminal'}
						onclick={() => submit(canReply ? 'reply' : 'message')}
						>{canReply ? 'Send' : 'Leave a note'}</Button
					>
					{#if canReply}
						<DropdownMenu.Root>
							<DropdownMenu.Trigger>
								{#snippet child({ props })}
									<Button
										{...props}
										type="button"
										size="sm"
										class="rounded-l-none border-l border-l-background/25 px-1"
										aria-label="Other ways to send"><ChevronUpIcon /></Button
									>
								{/snippet}
							</DropdownMenu.Trigger>
							<DropdownMenu.Content align="end" side="top" class="w-96">
								<DropdownMenu.Item
									disabled={off}
									class="data-disabled:opacity-75"
									onSelect={() => submit('reply')}
								>
									<SendIcon />
									<span class="flex flex-col"
										><span>Send</span><span class="text-xs text-muted-foreground"
											>Claude starts on it now, or right after what it is doing</span
										></span
									>
									<span
										class="ml-auto self-start pt-0.5 text-xs whitespace-nowrap text-muted-foreground"
										>Ctrl Enter</span
									>
								</DropdownMenu.Item>
								<DropdownMenu.Item
									disabled={off}
									class="data-disabled:opacity-75"
									onSelect={() => submit('message')}
								>
									<NotebookPenIcon />
									<span class="flex flex-col"
										><span>Leave as a note</span><span class="text-xs text-muted-foreground"
											>Starts nothing: Claude reads it together with your next prompt</span
										></span
									>
									<span
										class="ml-auto self-start pt-0.5 text-xs whitespace-nowrap text-muted-foreground"
										>Ctrl Shift Enter</span
									>
								</DropdownMenu.Item>
							</DropdownMenu.Content>
						</DropdownMenu.Root>
					{/if}
				</span>
			{:else}
				{#if canReply}
					<Button
						type="submit"
						size="sm"
						disabled={busy || tray.busy || empty || Boolean(draft?.editing)}
						needs="sessions:reply"
						title={tray.busy ? 'Waiting for the upload' : 'Send (Ctrl Enter)'}>Send</Button
					>
				{/if}
				<Button
					type="button"
					size="sm"
					variant={canReply ? 'outline' : 'default'}
					disabled={busy || tray.busy || empty || Boolean(draft?.editing)}
					needs="sessions:reply"
					title="Hand the text to Claude as context with its next prompt, without starting a turn (Ctrl Shift Enter)"
					onclick={() => submit('message')}>Next prompt</Button
				>
			{/if}
		{/snippet}
	</PromptField>
	{#if error}<p class="text-xs text-critical" role="alert">{error}</p>{/if}
	{#if !s.channel && !s.asleep && !moving && s.activity !== 'gone'}
		<p class="text-xs text-muted-foreground">
			{#if live.features(s.host).channel}
				To start a turn from here, the session needs the ccdash channel: exit it and run
				<code class="font-mono">claude --resume {s.id}</code>.
			{:else}
				Starting a turn from here needs the ccdash channel, off on {s.host}
				(<code class="font-mono">services.ccdash.claudeCode.channel.enable</code>).
			{/if}
			A note still reaches it with its next prompt.
		</p>
	{/if}
</div>
