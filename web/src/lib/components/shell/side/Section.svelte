<script lang="ts" module>
	/** Earlier sessions a project shows at first, and how many more a click adds. */
	const FEW = 3;
	const STEP = 15;
	/** A project untouched for this long is its heading only. */
	const QUIET_MS = 4 * 86_400_000;
</script>

<script lang="ts">
	// A project in the pane: its heading, the sessions with weight, and as
	// many of the earlier ones as were asked for, read from the hub when the
	// list's own reading does not have them.
	import { flip } from 'svelte/animate';
	import { motion } from '#lib/motion.svelte.js';
	import { untrack } from 'svelte';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { needs } from '#lib/access.svelte.js';
	import type { PastPage } from '#lib/api/types.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { Paged, type Asked, type PagedOptions } from '#lib/paged.svelte.js';
	import { projectMenu } from '#lib/session-menu.js';
	import { ago, byTouch, type Project } from '#lib/side-list.js';
	import { pastRow } from '#lib/side-rows.js';
	import { side } from '#lib/side.svelte.js';
	import { starter } from '#lib/starter.svelte.js';
	import { cn } from '#lib/utils.js';
	import Mark from './Mark.svelte';
	import Row from './Row.svelte';
	import type { Find } from './Said.svelte';

	let {
		project: p,
		find,
		picking,
		earlier,
		read,
		listed
	}: {
		project: Project;
		find: Find;
		/** The list shows what matches, not all there is. */
		picking: boolean;
		/** How the list asks for earlier sessions; `ask` makes the question. */
		earlier: Omit<PagedOptions<PastPage, Asked>, 'read'> & {
			ask: (limit: number, project: string) => Asked;
		};
		/** The earlier sessions the list has read, by id. */
		read: ReadonlySet<string>;
		/** The sessions that are in the list some other way. */
		listed: ReadonlySet<string>;
	} = $props();

	let want = $state(FEW);
	const open = $derived(
		picking || !(side.folded(p.key) ?? (!p.on.length && live.now - p.touched > QUIET_MS))
	);
	const short = $derived(open && !picking && p.unread > 0 && p.off.length < want);
	const own = new Paged({
		...untrack(() => earlier),
		// NOTE: some of them are open, so on the list already: a few more than wanted
		read: () => (short ? earlier.ask(want + STEP, p.key) : null)
	});
	const rest = $derived(own.items.filter((s) => !read.has(s.id)));
	const off = $derived(
		rest.length
			? [...p.off, ...rest.filter((s) => !listed.has(s.id)).map(pastRow)].sort(byTouch)
			: p.off
	);
	const shown = $derived(picking ? off : off.slice(0, want));
	const more = $derived(off.length - shown.length + Math.max(0, p.unread - rest.length));

	const ws = $derived(p.workspace ? live.wsName(p.workspace) : null);
	const name = $derived(p.project ?? ws ?? 'Outside the workspaces');
</script>

<section class={cn('group/project flex flex-col', open && 'mb-1.5')} data-project={p.key}>
	<h3
		class="sticky top-0 z-10 flex h-7 items-center rounded-md bg-sidebar px-1 data-menu-open:bg-sidebar-accent pointer-coarse:h-9"
		{@attach contextMenu(() => projectMenu(p.workspace, p.project, name))}
	>
		<button
			type="button"
			class="flex min-w-0 flex-1 items-center gap-1 rounded-sm py-1 text-left text-xs"
			aria-expanded={open}
			disabled={picking}
			onclick={() => side.fold(p.key, open)}
		>
			<ChevronRightIcon
				class="size-3 shrink-0 text-muted-foreground transition-transform {open ? 'rotate-90' : ''}"
			/>
			<span class="truncate font-semibold"><Highlight text={name} words={find.words} /></span>
			{#if p.project && ws}
				<span class="max-w-[45%] shrink-0 truncate text-muted-foreground"
					><Highlight text={ws} words={find.words} /></span
				>
			{/if}
			{#if !open}
				<span class="ml-auto flex items-center gap-1 pr-1.5 pl-1">
					{#each p.on.slice(0, 5) as r (r.id)}
						<Mark turn={r.turn} running={r.running} small />
					{/each}
					<span class="font-normal text-muted-foreground tabular-nums"
						>{ago(live.now - p.touched)}</span
					>
				</span>
			{/if}
		</button>
		{#if p.workspace}
			<button
				type="button"
				class="absolute right-1 rounded-sm bg-sidebar p-1 text-muted-foreground opacity-0 group-hover/project:opacity-100 hover:text-sidebar-foreground focus-visible:opacity-100 disabled:pointer-events-none pointer-coarse:static pointer-coarse:p-2 pointer-coarse:opacity-100"
				aria-label="New session in {name}"
				title="New session in {name}"
				onclick={() =>
					starter.show({ ws: p.workspace ?? undefined, project: p.project ?? undefined })}
				{...needs('sessions:launch')}><PlusIcon class="size-3.5" /></button
			>
		{/if}
	</h3>
	{#if open}
		{#each p.on as row (row.id)}<div animate:flip={{ duration: motion.ms(180) }}>
				<Row {row} {find} />
			</div>{/each}
		{#each shown as row (row.id)}<div animate:flip={{ duration: motion.ms(180) }}>
				<Row {row} {find} />
			</div>{/each}
		{#if more > 0}
			<button
				type="button"
				class="rounded-md py-[3px] pr-2.5 pl-8 text-left text-xs text-muted-foreground hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground pointer-coarse:py-2"
				onclick={() => (want = shown.length + STEP)}>{more} earlier</button
			>
		{/if}
		{#if own.error}
			<p class="py-1 pr-2.5 pl-8 text-xs text-critical" role="alert">{own.error}</p>
		{/if}
	{/if}
</section>
