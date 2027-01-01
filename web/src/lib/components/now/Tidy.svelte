<script lang="ts">
	// What has been lying about: conversations nobody wrote to for a week,
	// messages begun in ones that are closed, worktrees with nothing in them,
	// notes to look at again. A line each, opened where it can be done here.
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import XIcon from '@lucide/svelte/icons/x';
	import type { Draft, Session } from '#lib/api/types.js';
	import { needs } from '#lib/access.svelte.js';
	import SessionActions from '#lib/components/app/SessionActions.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { clearDraft } from '#lib/drafts.js';
	import { plain, plural, shorten } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { label } from '#lib/session.js';
	import { ago } from '#lib/side-list.js';
	import { told } from '#lib/told.svelte.js';
	import { putDraft } from '#lib/api/index.js';
	import { Unauthorized } from '#lib/api/client.js';
	import Section from './Section.svelte';

	let {
		old,
		drafts,
		empty,
		stale,
		place
	}: {
		old: { session: Session; touched: number }[];
		drafts: Draft[];
		/** Worktrees with nothing of their own. */
		empty: number;
		/** Notes the hub wants looked at. */
		stale: number;
		place: (s: Session) => string;
	} = $props();

	let open = $state<'old' | 'drafts' | null>(null);
	const toggle = (what: 'old' | 'drafts') => (open = open === what ? null : what);

	/** Drops a draft on the hub, then this device's copy of it. */
	async function drop(d: Draft) {
		try {
			await putDraft(d.key, '');
			clearDraft(d.key);
			live.drafts.delete(d.key);
			told.done('Draft dropped');
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else told.say(`The draft is still there: ${(e as Error).message}`, true);
		}
	}
	const row =
		'flex w-full items-center gap-2 px-3 py-2 text-left text-sm hover:bg-accent/50 pointer-coarse:py-3';
</script>

{#snippet head(what: 'old' | 'drafts', text: string, more: string)}
	<button type="button" class={row} aria-expanded={open === what} onclick={() => toggle(what)}>
		<ChevronRightIcon
			class="size-3.5 shrink-0 text-muted-foreground transition-transform {open === what
				? 'rotate-90'
				: ''}"
			aria-hidden="true"
		/>
		<span class="min-w-0 truncate">{text}</span>
		<span class="ml-auto shrink-0 text-xs text-muted-foreground">{more}</span>
	</button>
{/snippet}
{#snippet lead(href: string, text: string, more: string)}
	<a {href} class={row}>
		<span class="size-3.5 shrink-0" aria-hidden="true"></span>
		<span class="min-w-0 truncate">{text}</span>
		<span class="ml-auto shrink-0 text-xs text-muted-foreground">{more}</span>
	</a>
{/snippet}

{#if old.length || drafts.length || empty || stale}
	<Section title="Tidy up" testid="now-tidy">
		<div class="divide-y overflow-hidden rounded-xl border bg-card">
			{#if old.length}
				<div>
					{@render head(
						'old',
						`${plural(old.length, 'session')} nobody wrote to for a week`,
						`up to ${ago(live.now - old[0].touched)}`
					)}
					{#if open === 'old'}
						<ul class="max-h-96 divide-y overflow-y-auto border-t bg-muted/30">
							{#each old as { session: s, touched } (s.id)}
								<li class="flex min-w-0 items-center gap-2 py-1.5 pr-3 pl-8.5 text-sm">
									<a href="/sessions/{s.id}" class="min-w-0 truncate hover:underline">{label(s)}</a>
									<span class="max-w-[35%] shrink-0 truncate text-xs text-muted-foreground"
										>{place(s)} · {ago(live.now - touched)}</span
									>
									<span class="ml-auto shrink-0"
										><SessionActions session={s} pin={['resolve', 'kill']} /></span
									>
								</li>
							{/each}
						</ul>
					{/if}
				</div>
			{/if}
			{#if drafts.length}
				<div>
					{@render head(
						'drafts',
						`${plural(drafts.length, 'message')} begun in a session that is closed`,
						'never sent'
					)}
					{#if open === 'drafts'}
						<ul class="max-h-96 divide-y overflow-y-auto border-t bg-muted/30">
							{#each drafts as d (d.key)}
								<li class="flex min-w-0 items-center gap-2 py-1.5 pr-3 pl-8.5 text-sm">
									<a
										href="/sessions/{d.key.slice(d.key.indexOf(':') + 1)}"
										class="min-w-0 truncate hover:underline"
										title={d.text}>“{shorten(plain(d.text), 140)}”</a
									>
									<span class="ml-auto shrink-0 text-xs text-muted-foreground"
										>{ago(live.now - d.updated_at)}</span
									>
									<Button
										variant="ghost"
										size="icon-xs"
										class="shrink-0 pointer-coarse:size-8"
										aria-label="Drop this draft"
										title="Drop it"
										onclick={() => drop(d)}
										{...needs('sessions:reply')}><XIcon /></Button
									>
								</li>
							{/each}
						</ul>
					{/if}
				</div>
			{/if}
			{#if empty}
				{@render lead(
					'/worktrees?state=clean',
					`${plural(empty, 'worktree')} with nothing of ${empty === 1 ? 'its' : 'their'} own`,
					'can go'
				)}
			{/if}
			{#if stale}
				{@render lead('/projects', `${plural(stale, 'note')} to look at again`, 'not used lately')}
			{/if}
		</div>
	</Section>
{/if}
