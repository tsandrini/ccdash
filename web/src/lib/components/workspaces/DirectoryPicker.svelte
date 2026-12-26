<script lang="ts">
	// A directory on a machine, typed or walked to: the field, and under it
	// what that machine has there. Where the directory can be a workspace,
	// what is in it can be ticked to become its projects.
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import CornerLeftUpIcon from '@lucide/svelte/icons/corner-left-up';
	import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
	import FolderIcon from '@lucide/svelte/icons/folder';
	import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
	import { untrack } from 'svelte';
	import { Unauthorized } from '#lib/api/client.js';
	import { lookAt } from '#lib/api/index.js';
	import type { Below, LookedAt } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { joinDir, lastOf, likelyProjects, parentDir } from '#lib/workspace-registry.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let {
		host,
		value = $bindable(''),
		seen = $bindable(null),
		picks = $bindable([]),
		ticks = true,
		folded = false,
		browsing = $bindable(false),
		label = 'Directory',
		describedby,
		onwalk,
		onfail
	}: {
		host: string;
		/** The directory: `~/…` or a whole path. */
		value?: string;
		/** What the machine has at `value`; null while it is asked. */
		seen?: LookedAt | null;
		/** The directories in it ticked to become projects. */
		picks?: string[];
		/** What is in it can be ticked to become projects. */
		ticks?: boolean;
		/** What is there is shown when asked for (Browse): the path is mostly enough. */
		folded?: boolean;
		browsing?: boolean;
		/** What the field is called. */
		label?: string;
		/** The id of the text about the field. */
		describedby?: string;
		/** The owner walked or typed: the directory is theirs now. */
		onwalk?: () => void;
		/** Why the machine could not say; '' once it is asked again. */
		onfail?: (why: string) => void;
	} = $props();

	/** What the list shows: the directory itself, or the one it is typed in. */
	let listed = $state<LookedAt | null>(null);
	/** The list is of the picked directory itself. */
	let inIt = $state(false);
	/** What is typed of a name in it that is not there (yet). */
	let typed = $state('');

	$effect(() => {
		const [h, dir] = [host, value.trim()];
		if (!h) return;
		seen = null;
		untrack(() => onfail?.(''));
		let stale = false;
		const ask = async () => {
			try {
				const at = dir ? await lookAt(h, dir) : null;
				if (stale) return;
				const inside = at?.facts.exists;
				let list = inside ? at : null;
				// NOTE: a name being typed: what is beside it, or beside the first directory
				// above it that is there
				let above = parentDir(at?.directory || dir) ?? '~';
				let missing = lastOf(dir);
				while (!list) {
					const next = await lookAt(h, above);
					if (stale) return;
					const up = parentDir(above);
					if (next.facts.exists || !up) list = next;
					else [missing, above] = [lastOf(above), up];
				}
				if (stale) return;
				seen = at;
				listed = list;
				inIt = inside === true;
				typed = inside ? '' : missing;
				picks = at && inside && !at.problem ? likelyProjects(at.facts.directories) : [];
			} catch (e) {
				if (stale) return;
				if (e instanceof Unauthorized) live.needToken = true;
				else onfail?.((e as Error).message);
				listed = null;
			}
		};
		// NOTE: every machine's answer goes over the network: not one per letter
		const timer = setTimeout(ask, untrack(() => listed) ? 200 : 0);
		return () => {
			stale = true;
			clearTimeout(timer);
		};
	});

	const rows = $derived(
		(listed?.facts.directories ?? []).filter((d) =>
			d.name.toLowerCase().includes(typed.toLowerCase())
		)
	);
	/** The list is of the picked directory, which can be a workspace: its rows are its projects-to-be. */
	const ticking = $derived(ticks && inIt && seen !== null && !seen.problem);
	const above = $derived(
		listed ? (parentDir(listed.directory) ?? (listed.path ? parentDir(listed.path) : null)) : null
	);

	/** The workspace a row is the directory of, in words. */
	const workspaceAt = (row: Below): string | undefined => {
		const path = listed ? joinDir(listed.path, row.name) : '';
		const is = ['in_use', 'arriving', 'missing', 'to_make'];
		const of = workspaces.cards.find((c) =>
			c.machines.some((m) => m.host === host && m.path === path && is.includes(m.state))
		);
		return (
			of && (of.archived_at === null ? `workspace ${of.name}` : `archived workspace ${of.name}`)
		);
	};

	function walk(dir: string) {
		value = dir;
		onwalk?.();
	}

	function tick(name: string, on: boolean) {
		picks = on ? [...picks, name] : picks.filter((p) => p !== name);
	}
</script>

<div class="flex flex-col gap-1.5" data-testid="directory-picker">
	<div class="flex gap-2">
		<Input
			bind:value
			oninput={() => onwalk?.()}
			class="font-mono text-sm"
			placeholder="~/code"
			autocomplete="off"
			autocapitalize="off"
			spellcheck={false}
			aria-label={label}
			aria-describedby={describedby}
		/>
		{#if folded}
			<Button
				variant="outline"
				type="button"
				aria-expanded={browsing}
				onclick={() => (browsing = !browsing)}><FolderOpenIcon /> Browse</Button
			>
		{/if}
	</div>
	{#if listed && (!folded || browsing)}
		<div class="overflow-hidden rounded-lg border bg-card text-sm">
			<div class="flex items-center gap-2 border-b px-2.5 py-1.5 text-xs text-muted-foreground">
				<span class="min-w-0 flex-1 truncate font-mono" title={listed.path}>{listed.path}</span>
				{#if ticking && rows.length}
					<button
						type="button"
						class="shrink-0 underline-offset-2 hover:underline"
						onclick={() => (picks = picks.length ? [] : rows.map((r) => r.name))}
						>{picks.length ? 'None' : 'All'}</button
					>
				{/if}
			</div>
			<ul class="max-h-48 overflow-y-auto py-1" aria-label="In {listed.path}">
				{#if above}
					<li>
						<button
							type="button"
							class="flex min-h-8 w-full items-center gap-2 px-2.5 text-left text-muted-foreground hover:bg-accent"
							onclick={() => walk(above)}
						>
							<CornerLeftUpIcon class="size-4 shrink-0" /> Up
						</button>
					</li>
				{/if}
				{#each rows as row (row.name)}
					{@const of = workspaceAt(row)}
					<li class="flex min-h-8 items-center hover:bg-accent">
						{#if ticking}
							<label class="flex min-w-0 flex-1 items-center gap-2 py-1 pl-2.5">
								<Checkbox
									checked={picks.includes(row.name)}
									onCheckedChange={(on) => tick(row.name, on === true)}
									aria-label="{row.name} becomes a project"
								/>
								{@render folder(row)}
							</label>
							<button
								type="button"
								class="flex size-8 shrink-0 items-center justify-center text-muted-foreground hover:text-foreground"
								aria-label="Go into {row.name}"
								title="Go into {row.name}"
								onclick={() => walk(joinDir(listed!.directory, row.name))}
								><ChevronRightIcon class="size-4" /></button
							>
						{:else}
							<button
								type="button"
								class="flex min-w-0 flex-1 items-center gap-2 self-stretch px-2.5 text-left disabled:opacity-50"
								disabled={of !== undefined}
								onclick={() => walk(joinDir(listed!.directory, row.name))}
							>
								{@render folder(row)}
								{#if of}<span class="ml-auto shrink-0 text-xs text-muted-foreground">{of}</span
									>{/if}
							</button>
						{/if}
					</li>
				{:else}
					<li class="px-2.5 py-1.5 text-xs text-muted-foreground">
						{typed ? `Nothing here is called ${typed}.` : 'No directories in it.'}
					</li>
				{/each}
				{#if listed.facts.unfit}
					<li class="px-2.5 py-1.5 text-xs text-muted-foreground">
						{plural(listed.facts.unfit, 'directory', 'directories')} left out: a space or another sign
						in the name.
					</li>
				{/if}
				{#if listed.facts.more}
					<li class="px-2.5 py-1.5 text-xs text-muted-foreground">More than fit: type its name.</li>
				{/if}
			</ul>
		</div>
	{/if}
</div>

{#snippet folder(row: Below)}
	{#if row.git}<FolderGitIcon class="size-4 shrink-0 text-muted-foreground" />
	{:else}<FolderIcon class="size-4 shrink-0 text-muted-foreground" />{/if}
	<span class="truncate">{row.name}</span>
{/snippet}
