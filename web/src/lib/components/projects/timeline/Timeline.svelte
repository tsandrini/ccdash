<script lang="ts">
	// Progress by day, the day beside its entries, and these under the
	// session that logged them, which is named once.
	import type { Entry } from '#lib/api/types.js';
	import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import { fmtTime, plural } from '#lib/format.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { bare } from '#lib/now.js';
	import EntryText from './EntryText.svelte';
	import { EntryReader } from './reader.svelte.js';

	type Day = { key: string; day: string; items: Entry[]; whole: boolean };
	type Chapter = { key: string; by: Entry['by']; on: Entry['on']; items: Entry[] };

	let {
		ws,
		days,
		words,
		showProject
	}: {
		ws: string;
		days: Day[];
		words: string[];
		showProject: boolean;
	} = $props();

	const reader = new EntryReader(() => ws);

	/** A day's entries by the session that logged them, the latest first. */
	function chapters(items: Entry[]): Chapter[] {
		const out: Chapter[] = [];
		for (const e of items) {
			const key = e.by?.session ?? 'nobody';
			const c = out.find((one) => one.key === key);
			if (c) c.items.push(e);
			else out.push({ key, by: e.by, on: e.on, items: [e] });
		}
		for (const c of out) if (c.items.some((e) => e.on?.slug !== c.on?.slug)) c.on = null;
		return out;
	}
</script>

{#snippet who(by: Entry['by'])}
	{#if by}
		<a href="/sessions/{by.session}" class="min-w-0 truncate hover:text-foreground hover:underline"
			>{by.label}</a
		>
		{#if by.live}<i
				class="size-1.5 shrink-0 rounded-full bg-working"
				aria-label="still running"
				title="Still running"
			></i>{/if}
	{:else}<span>Without a session</span>{/if}
{/snippet}

<div class="@container flex flex-col">
	{#each days as d (d.key)}
		<section
			class="flex flex-col gap-x-6 gap-y-2 border-t border-border/60 py-4 first:border-t-0 first:pt-0 @3xl:flex-row"
		>
			<h3
				class="flex shrink-0 items-baseline gap-2 self-start text-sm font-semibold @3xl:sticky @3xl:top-4 @3xl:w-28 @3xl:flex-col @3xl:gap-0"
			>
				{d.day}
				{#if d.whole}<span class="text-xs font-normal text-muted-foreground"
						>{plural(d.items.length, 'entry', 'entries')}</span
					>{/if}
			</h3>
			<div class="flex min-w-0 flex-1 flex-col gap-4">
				{#each chapters(d.items) as c (c.key)}
					<div>
						<div class="flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
							<span class="flex max-w-[65%] shrink-0 items-center gap-1.5 font-medium"
								>{@render who(c.by)}</span
							>
							{#if c.on}
								{@const on = c.on}
								<button
									type="button"
									class="flex min-w-0 items-center gap-1 hover:text-foreground hover:underline"
									onclick={() => notePanel.show(ws, on.slug)}
								>
									{#if on.status === 'archived'}<CircleCheckIcon
											class="size-3 shrink-0 text-your-turn"
										/>{:else}<CircleDotIcon class="size-3 shrink-0" />{/if}
									<span class="truncate">{bare(on.title ?? on.slug)}</span>
								</button>
							{/if}
						</div>
						<ol class="mt-1 flex flex-col">
							{#each c.items as e, i (e.slug)}
								<li class="group/entry relative flex min-w-0 gap-3 pb-2.5 last:pb-0">
									<span class="relative w-2 shrink-0" aria-hidden="true">
										{#if i < c.items.length - 1}<i
												class="absolute top-[0.85rem] -bottom-[0.35rem] left-[3.5px] w-px bg-border"
											></i>{/if}
										<i
											class="absolute top-[7px] left-px size-1.5 rounded-full {i === 0
												? 'bg-foreground/60'
												: 'bg-foreground/25'}"
										></i>
									</span>
									<EntryText {ws} entry={e} {words} {reader} issue={!c.on} />
									<span class="shrink-0 text-xs leading-5 text-muted-foreground tabular-nums"
										>{#if showProject && e.project}{e.project} ·
										{/if}{fmtTime(e.logged_at)}</span
									>
								</li>
							{/each}
						</ol>
					</div>
				{/each}
			</div>
		</section>
	{/each}
</div>
