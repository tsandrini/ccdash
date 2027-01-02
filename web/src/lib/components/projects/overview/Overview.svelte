<script lang="ts">
	// The Projects page: the pinned ones on top, then a workspace after the
	// other under its band, its projects with the latest touched first or
	// as a hand put them, and those nobody touched for weeks small. A
	// project is dragged to where it should be, onto the pinned ones too;
	// its menu has the same.
	import { flip } from 'svelte/animate';
	import ArrowDownIcon from '@lucide/svelte/icons/arrow-down';
	import ArrowUpIcon from '@lucide/svelte/icons/arrow-up';
	import Maximize2Icon from '@lucide/svelte/icons/maximize-2';
	import Minimize2Icon from '@lucide/svelte/icons/minimize-2';
	import PinIcon from '@lucide/svelte/icons/pin';
	import PinOffIcon from '@lucide/svelte/icons/pin-off';
	import type { Tombstone, WorkspaceProjects } from '#lib/api/types.js';
	import NoteRow from '#lib/components/notes/NoteRow.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { DragList } from '#lib/drag-list.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import type { Menu, MenuItem } from '#lib/menu.js';
	import { motion } from '#lib/motion.svelte.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import { isIn, keyOf, placed, put } from '#lib/project-order.js';
	import { removalText } from '#lib/project-registry.js';
	import { projectMenu } from '#lib/session-menu.js';
	import { shelf } from '#lib/shelf.svelte.js';
	import SmallTile from './SmallTile.svelte';
	import { standingFor, type Standing } from './standing.js';
	import Tile from './Tile.svelte';
	import WorkspaceBand from './WorkspaceBand.svelte';

	let {
		workspaces,
		onnew,
		onrestore
	}: {
		workspaces: WorkspaceProjects[];
		/** New project in a workspace. */
		onnew: (ws: string) => void;
		onrestore: (ws: string, removed: Tombstone) => void;
	} = $props();

	const PINNED = 'pinned';
	const all = $derived(
		workspaces.flatMap((w) => w.projects.map((p) => standingFor(w.name, p, live.list, live.now)))
	);
	const byKey = $derived(new Map(all.map((s) => [s.key, s])));
	const latest = (a: Standing, b: Standing) =>
		Number(b.going.length > 0) - Number(a.going.length > 0) || b.touched - a.touched;

	/** The list of a workspace's small ones, beside that of its large ones. */
	const SMALL = ':small';
	const wsOf = (zone: string) => zone.replace(SMALL, '');
	const drag = new DragList(
		({ key, zone, from, before }) => {
			if (zone === PINNED) return shelf.pin(key, before);
			if (from === PINNED) shelf.unpin(key);
			if (zone.endsWith(SMALL)) shelf.shrink(key);
			else shelf.arrange(zone, put(keysIn(zone), key, before));
		},
		(key, zone) => !shelf.why && (zone === PINNED || isIn(wsOf(zone), key))
	);

	const pins = $derived(shelf.pins.filter((k) => byKey.get(k)?.project));
	const shown = (keys: string[]) => keys.map((k) => byKey.get(k)).filter((s) => s !== undefined);
	const pinned = $derived(shown(drag.show(PINNED, pins)));

	/** Drawn small: nobody touched it for weeks, or a hand put it there. */
	const isSmall = (s: Standing) =>
		shelf.isSmall(s.key) ? !s.going.length : s.quiet && !shelf.order(s.ws).includes(s.key);
	const inside = (ws: string) =>
		all.filter((s) => s.ws === ws && s.project && !pins.includes(s.key));
	/** A workspace's large projects in their order, without the pinned ones. */
	const loud = (ws: string) =>
		placed(
			inside(ws)
				.filter((s) => !isSmall(s))
				.sort(latest),
			(s) => s.key,
			shelf.order(ws)
		);
	const keysIn = (ws: string) => loud(ws).map((s) => s.key);
	// NOTE: by name: what is looked up rarely is looked up by name
	const byName = (a: Standing, b: Standing) => a.project!.localeCompare(b.project!);
	const small = (ws: string) =>
		shown(
			drag.show(
				ws + SMALL,
				inside(ws)
					.filter(isSmall)
					.map((s) => s.key)
			)
		).sort(byName);

	function menuOf(s: Standing): Menu | null {
		const menu = projectMenu(s.ws, s.project, s.project ?? live.wsName(s.ws));
		if (!menu) return null;
		const isPinned = pins.includes(s.key);
		const list = isPinned ? pins : keysIn(s.ws);
		const at = list.indexOf(s.key);
		const little = !isPinned && isSmall(s);
		const to = (before: string | null) =>
			isPinned ? shelf.pin(s.key, before) : shelf.arrange(s.ws, put(list, s.key, before));
		const place: MenuItem[] = [
			{
				id: 'pin',
				label: isPinned ? 'Unpin' : 'Pin to the top',
				icon: isPinned ? PinOffIcon : PinIcon,
				why: shelf.why,
				run: () => (isPinned ? shelf.unpin(s.key) : shelf.pin(s.key))
			}
		];
		if (!isPinned)
			place.push({
				id: 'size',
				label: little ? 'Show it large' : 'Show it small',
				icon: little ? Maximize2Icon : Minimize2Icon,
				why: shelf.why,
				run: () => (little ? shelf.arrange(s.ws, [...keysIn(s.ws), s.key]) : shelf.shrink(s.key))
			});
		if (at > 0)
			place.push({
				id: 'up',
				label: 'Move up',
				icon: ArrowUpIcon,
				why: shelf.why,
				run: () => to(list[at - 1])
			});
		if (at >= 0 && at < list.length - 1)
			place.push({
				id: 'down',
				label: 'Move down',
				icon: ArrowDownIcon,
				why: shelf.why,
				run: () => to(list[at + 2] ?? null)
			});
		return { ...menu, groups: [menu.groups[0], place, ...menu.groups.slice(1)] };
	}

	/** What is unfolded: a workspace's flagged notes, its removed projects. */
	let open = $state<Record<string, 'flagged' | 'removed' | null>>({});
	const unfold = (ws: string, what: 'flagged' | 'removed') =>
		(open[ws] = open[ws] === what ? null : what);
	const glide = $derived({ duration: motion.ms(160) });
	const TILES = 'grid grid-cols-1 gap-2 @lg:grid-cols-2 @4xl:grid-cols-4';
</script>

<div class="flex flex-col gap-6" {@attach drag.around}>
	{#if pinned.length || drag.now}
		<section aria-label="Pinned" data-testid="pinned-projects">
			<h2 class="mb-2 flex items-center gap-1.5 px-1 text-xs font-medium text-muted-foreground">
				<PinIcon class="size-3" /> Pinned
			</h2>
			<ul class="{TILES} min-h-24" data-drop={PINNED} data-across>
				{#each pinned as s (s.key)}
					<li
						data-drag={s.key}
						class="min-w-0"
						class:opacity-30={drag.now?.key === s.key}
						animate:flip={glide}
					>
						<Tile {s} menu={() => menuOf(s)} where />
					</li>
				{/each}
			</ul>
		</section>
	{/if}
	{#each workspaces as w (w.name)}
		{@const rows = shown(drag.show(w.name, keysIn(w.name)))}
		{@const rest = small(w.name)}
		{@const home = drag.now !== null && isIn(w.name, drag.now.key)}
		<section
			class="group/ws"
			aria-label="Workspace {live.wsName(w.name)}"
			data-testid="workspace-{w.name}"
		>
			<WorkspaceBand
				{w}
				own={byKey.get(keyOf(w.name, null))}
				open={open[w.name] ?? null}
				{onnew}
				onopen={(what) => unfold(w.name, what)}
			/>
			{#if open[w.name] === 'flagged'}
				<ul class="mb-2 divide-y rounded-xl border border-warning/40 bg-card">
					{#each w.flagged as c (c.slug)}
						<li>
							<NoteRow
								card={c}
								kind
								project
								reason
								onclick={() => notePanel.show(w.name, c.slug)}
							/>
						</li>
					{/each}
				</ul>
			{/if}
			{#if rows.length || home}
				<ul class="{TILES} {home ? 'min-h-12' : ''}" data-drop={w.name} data-across>
					{#each rows as s (s.key)}
						<li
							data-drag={s.key}
							class="min-w-0"
							class:opacity-30={drag.now?.key === s.key}
							animate:flip={glide}
						>
							<Tile {s} menu={() => menuOf(s)} />
						</li>
					{/each}
				</ul>
			{/if}
			{#if rest.length || home}
				<ul
					class="{TILES} {rows.length || home ? 'mt-2' : ''} {home ? 'min-h-9' : ''}"
					data-drop="{w.name}{SMALL}"
					data-across
					data-testid="small-projects"
				>
					{#each rest as s (s.key)}
						<li
							data-drag={s.key}
							class="min-w-0"
							class:opacity-30={drag.now?.key === s.key}
							animate:flip={glide}
						>
							<SmallTile {s} menu={() => menuOf(s)} />
						</li>
					{/each}
				</ul>
			{/if}
			{#if open[w.name] === 'removed'}
				<ul class="mt-2 divide-y rounded-xl border bg-card" data-testid="removed-projects">
					{#each w.removed as r (r.name)}
						<li class="flex flex-wrap items-center gap-x-2 gap-y-1 px-3 py-2 text-sm">
							<span class="font-medium">{r.name}</span>
							<span class="text-xs text-muted-foreground"
								>{removalText(r.removed_at, r.notes, live.now)}</span
							>
							<Button
								variant="outline"
								size="xs"
								class="ml-auto"
								needs="projects:manage"
								onclick={() => onrestore(w.name, r)}>Restore…</Button
							>
						</li>
					{/each}
				</ul>
			{/if}
		</section>
	{/each}
</div>
