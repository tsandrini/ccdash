<script lang="ts">
	// A session that waits for the owner, with the answer to give in place:
	// what it asks, or its last words and a field. Its name leads to the chat.
	import type { Session } from '#lib/api/types.js';
	import AskCard from '#lib/components/app/AskCard.svelte';
	import Clock from '#lib/components/app/Clock.svelte';
	import SessionActions from '#lib/components/app/SessionActions.svelte';
	import Mark from '#lib/components/shell/side/Mark.svelte';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { plain } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { STUCK_MS } from '#lib/now.js';
	import { sessionMenu } from '#lib/session-menu.js';
	import { isBackground, label } from '#lib/session.js';
	import { cn } from '#lib/utils.js';
	import QuickReply from './QuickReply.svelte';

	let { session: s, place }: { session: Session; place: string } = $props();

	const ask = $derived(s.asks[0]);
	const said = $derived(plain(s.reply?.text));
	/** A message from here that the session has not taken. */
	const sent = $derived(s.outbox?.at(-1));
	const asking = $derived(Boolean(ask) || s.activity === 'permission');
	/** Typed to from here: one from before ccdash tells nothing and hears nothing. */
	const answers = $derived(!asking && s.hooked && !(isBackground(s) && !s.channel));
</script>

<article
	class={cn(
		'flex min-w-0 flex-col gap-2.5 rounded-xl border border-t-2 bg-card p-3',
		asking ? 'border-t-permission' : 'border-t-your-turn'
	)}
	data-testid="now-waiting"
	data-activity={s.activity}
	{@attach contextMenu(() => sessionMenu(s))}
>
	<header class="flex min-w-0 items-center gap-2">
		<Mark turn={asking ? 'permission' : 'your_turn'} running={!s.asleep} />
		<a href="/sessions/{s.id}" class="min-w-0 truncate text-sm font-medium hover:underline"
			>{label(s)}</a
		>
		<span class="max-w-[35%] shrink-0 truncate text-xs text-muted-foreground">{place}</span>
		<Clock since={s.activity_since} class="ml-auto shrink-0 text-xs" />
		<SessionActions session={s} />
	</header>
	{#if ask}
		<AskCard session={s.id} {ask} count={s.asks.length} bare />
	{:else if asking}
		<p class="font-mono text-xs break-words">{s.waiting_for ?? 'It asks for a permission.'}</p>
		<p class="text-xs text-muted-foreground">
			Answer it in its terminal on {s.host}{live.connected(s.host) ? '' : ', which is away'}.
		</p>
	{:else if said}
		<a
			href="/sessions/{s.id}"
			class="line-clamp-4 text-sm leading-relaxed text-foreground/85 hover:text-foreground"
			>{said}</a
		>
	{/if}
	{#if sent}
		<p class="flex min-w-0 items-baseline gap-1.5 text-xs" role="status">
			<span class="shrink-0 text-muted-foreground"
				>{live.now - sent.at > STUCK_MS ? '⚠︎ Not picked up yet' : 'On its way'}</span
			>
			<span class="min-w-0 truncate">“{plain(sent.text)}”</span>
		</p>
	{/if}
	{#if answers}<QuickReply session={s} />{/if}
</article>
