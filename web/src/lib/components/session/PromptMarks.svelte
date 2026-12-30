<script lang="ts">
	// Your prompts as marks at the chat's edge: where you are, and on hover
	// what each was, to jump to it.
	import { fetchPrompts, type Prompt } from '#lib/api/index.js';
	import { fmtStamp } from '#lib/format.js';
	import type { Convo } from './convo.svelte.js';

	let { convo, scroller }: { convo: Convo; scroller: HTMLElement | null } = $props();

	const MOST = 60;
	let prompts = $state.raw<Prompt[]>([]);
	let here = $state(0);
	const newest = $derived(convo.exchanges.at(-1)?.id);
	$effect(() => {
		void newest;
		const id = convo.id;
		fetchPrompts({ session: id, limit: 100 })
			.then((page) => id === convo.id && (prompts = page.items.toReversed()))
			.catch(() => {});
	});
	const shown = $derived(prompts.slice(-MOST));

	$effect(() => {
		const el = scroller;
		if (!el) return;
		const look = () => {
			const top = el.getBoundingClientRect().top + 80;
			const seen = [...el.querySelectorAll<HTMLElement>('[data-ex]')].findLast(
				(x) => x.getBoundingClientRect().top <= top
			);
			here = Number(seen?.dataset.ex ?? 0);
		};
		look();
		el.addEventListener('scroll', look, { passive: true });
		return () => el.removeEventListener('scroll', look);
	});
	const current = $derived(shown.findLastIndex((p) => p.at <= here));

	async function go(p: Prompt) {
		if ((convo.exchanges[0]?.at ?? Infinity) > p.at) await convo.reach(p.at);
		await new Promise((done) => setTimeout(done, 80));
		scroller?.querySelector(`[data-ex="${p.at}"]`)?.scrollIntoView({ block: 'start' });
	}
</script>

{#if shown.length > 2}
	<nav
		class="group/outline absolute top-1/2 right-0.5 z-10 flex max-h-[80%] -translate-y-1/2 flex-col items-end"
		aria-label="Your prompts"
		data-testid="outline"
	>
		<div class="flex flex-col items-end gap-[5px] py-2 pl-3 group-hover/outline:hidden">
			{#each shown as p, i (p.at)}<i
					class="h-[2px] rounded-full {i === current
						? 'w-3 bg-foreground'
						: 'w-1.5 bg-foreground/25'}"
				></i>{/each}
		</div>
		<ol
			class="hidden max-h-[70vh] w-80 flex-col overflow-y-auto rounded-lg border bg-popover p-1 text-popover-foreground shadow-lg group-hover/outline:flex"
		>
			{#each shown as p, i (p.at)}
				<li>
					<button
						type="button"
						class="block w-full truncate rounded-md px-2 py-1 text-left text-[0.8125rem] hover:bg-foreground/[0.06] {i ===
						current
							? 'bg-foreground/[0.06] font-medium'
							: 'text-muted-foreground'}"
						title="{fmtStamp(p.at)}&#10;{p.text.slice(0, 400)}"
						onclick={() => go(p)}>{p.text.replace(/\s+/g, ' ').slice(0, 120)}</button
					>
				</li>
			{/each}
		</ol>
	</nav>
{/if}
