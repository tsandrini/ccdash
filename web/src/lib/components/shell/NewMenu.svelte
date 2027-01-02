<script lang="ts">
	// The plus: everything the panel can make, from any page. It knows the
	// project the page is about, so a session or an issue started here
	// lands there. `c` opens it, then each row has its letter. `look` is
	// where it is: the rail's square with a menu, or the phone's tab bar
	// with a sheet.
	import type { Component } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import FolderKanbanIcon from '@lucide/svelte/icons/folder-kanban';
	import FolderPlusIcon from '@lucide/svelte/icons/folder-plus';
	import MessageSquarePlusIcon from '@lucide/svelte/icons/message-square-plus';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import ScrollTextIcon from '@lucide/svelte/icons/scroll-text';
	import SquareTerminalIcon from '@lucide/svelte/icons/square-terminal';
	import { access, needs } from '#lib/access.svelte.js';
	import type { Permission } from '#lib/api/types.js';
	import NewProjectDialog from '#lib/components/projects/NewProjectDialog.svelte';
	import NewWorkspaceDialog from '#lib/components/workspaces/NewWorkspaceDialog.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { newNoteHref } from '#lib/notes.js';
	import { runOn } from '#lib/run.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { starter } from '#lib/starter.svelte.js';

	let { look = 'rail', class: className }: { look?: 'rail' | 'tab'; class?: string } = $props();

	let open = $state(false);
	let creating = $state(false);
	let creatingWorkspace = $state(false);
	let trigger = $state<HTMLElement | null>(null);

	/** What the page is about: its project, else the picked workspace. */
	const here = $derived.by((): { ws: string; project?: string | null } | null => {
		const { ws, project, id } = page.params;
		if (ws) return { ws, project: project ?? null };
		const session =
			id && page.route.id?.startsWith('/sessions') ? live.sessions.get(id) : undefined;
		if (session?.workspace) return { ws: session.workspace, project: session.project ?? null };
		// NOTE: a workspace alone in scope says nothing of a project: that is left to pick
		return scope.current.ws.length === 1 ? { ws: scope.current.ws[0] } : null;
	});
	/** Machines that keep shells, this one first. */
	const shells = $derived(
		live.hosts
			.filter((h) => h.connected && h.features.terminal)
			.map((h) => h.name)
			.sort((a, b) => Number(b === live.here) - Number(a === live.here))
	);
	const noteWs = $derived(here?.ws ?? scope.current.ws[0] ?? live.workspaces[0] ?? '');

	const title = $derived(here ? `New in ${here.project ?? live.wsName(here.ws)}` : 'New');

	type Row = {
		key: string;
		label: string;
		about: string;
		icon: Component;
		needs: Permission;
		run: () => void;
		/** Set apart from the rows above it. */
		line?: boolean;
		off?: boolean;
	};

	const session = () => starter.show(here ?? {});
	const shell = (host: string) => runOn({ host, cwd: '', commands: [], title: '' });

	const rows = $derived<Row[]>([
		{
			key: 's',
			label: 'Session',
			about: 'Claude on one of your machines',
			icon: MessageSquarePlusIcon,
			needs: 'sessions:launch',
			run: session
		},
		{
			key: 't',
			label: 'Terminal',
			about: shells.length ? `A shell on ${shells[0]}` : 'No machine keeps shells now',
			icon: SquareTerminalIcon,
			needs: 'shells:use',
			run: () => shells[0] && shell(shells[0]),
			off: !shells.length
		},
		{
			key: 'i',
			label: 'Issue',
			about: 'Something to do or to fix',
			icon: CircleDotIcon,
			needs: 'notes:write',
			run: () => goto(newNoteHref(noteWs, 'issue', here?.project)),
			line: true
		},
		{
			key: 'd',
			label: 'Document',
			about: 'A plan, a spec, a write-up',
			icon: FileTextIcon,
			needs: 'notes:write',
			run: () => goto(newNoteHref(noteWs, 'doc', here?.project))
		},
		{
			key: 'p',
			label: 'Project',
			about: 'A new directory, or one you have',
			icon: FolderKanbanIcon,
			needs: 'projects:manage',
			run: () => (creating = true),
			line: true
		},
		{
			key: 'w',
			label: 'Workspace',
			about: 'A directory that holds projects',
			icon: FolderPlusIcon,
			needs: 'workspaces:manage',
			run: () => (creatingWorkspace = true),
			off: access.limited
		},
		{
			key: 'h',
			label: 'Instruction or skill',
			about: 'What Claude is told on every machine',
			icon: ScrollTextIcon,
			needs: 'harness:write',
			run: () => goto('/harness/new')
		}
	]);

	function pick(row: Row) {
		open = false;
		row.run();
	}

	/** `c` outside a field opens the one that is on screen. */
	function onwindowkey(event: KeyboardEvent) {
		if (event.key !== 'c' || event.ctrlKey || event.metaKey || event.altKey) return;
		const field = 'input, textarea, select, [contenteditable], [role=dialog], [role=menu], .xterm';
		if ((event.target as HTMLElement).closest(field) || !trigger?.offsetParent) return;
		event.preventDefault();
		open = true;
	}

	function onmenukey(event: KeyboardEvent) {
		if (event.ctrlKey || event.metaKey || event.altKey) return;
		const row = rows.find((r) => r.key === event.key.toLowerCase());
		if (!row) return;
		// NOTE: else the menu's own type-ahead takes the letter
		event.preventDefault();
		// NOTE: with several machines the row opens the list of them
		if (row.key === 't' && shells.length > 1) {
			const machines = '[data-testid=new-t]';
			(event.currentTarget as HTMLElement).querySelector<HTMLElement>(machines)?.click();
			return;
		}
		if (!row.off && access.can(row.needs)) pick(row);
	}
</script>

<svelte:window onkeydown={onwindowkey} />

<NewProjectDialog bind:open={creating} workspace={here?.ws ?? ''} />
<NewWorkspaceDialog bind:open={creatingWorkspace} />

{#if look === 'tab'}
	<Button
		bind:ref={trigger}
		class="h-10 w-14 rounded-full [&_svg]:size-5"
		aria-label="New"
		data-testid="new"
		aria-haspopup="dialog"
		onclick={() => (open = true)}
	>
		<PlusIcon />
	</Button>
	<Sheet.Root bind:open>
		<Sheet.Content
			side="bottom"
			class="gap-0 rounded-t-2xl p-0 pb-[max(0.75rem,env(safe-area-inset-bottom))]"
			showCloseButton={false}
			data-testid="new-sheet"
		>
			<i class="mx-auto mt-2 h-1 w-9 rounded-full bg-foreground/15" aria-hidden="true"></i>
			<Sheet.Header class="px-5 pt-3 pb-1">
				<Sheet.Title>{title}</Sheet.Title>
				<Sheet.Description class="sr-only">What to make</Sheet.Description>
			</Sheet.Header>
			<div class="flex flex-col px-2">
				{#each rows as row (row.key)}
					<button
						type="button"
						disabled={row.off}
						data-testid="new-{row.key}"
						class="flex min-h-13 items-center gap-3.5 rounded-lg px-3 text-left active:bg-accent disabled:opacity-50 [&_svg]:size-5"
						onclick={() => pick(row)}
						{...needs(row.needs)}
					>
						{@render what(row, row.about)}
					</button>
					{#if row.key === 't' && shells.length > 1}
						<div class="flex flex-wrap gap-1.5 pr-3 pb-2 pl-11.5">
							{#each shells as host (host)}
								<Button
									variant="outline"
									size="sm"
									needs="shells:use"
									onclick={() => {
										open = false;
										shell(host);
									}}>{host}</Button
								>
							{/each}
						</div>
					{/if}
				{/each}
			</div>
		</Sheet.Content>
	</Sheet.Root>
{:else}
	<DropdownMenu.Root bind:open>
		<DropdownMenu.Trigger>
			{#snippet child({ props })}
				<Button
					{...props}
					bind:ref={trigger}
					size="icon-lg"
					class={className}
					aria-label="New"
					data-testid="new"
					title="Make something (c)"
				>
					<PlusIcon />
				</Button>
			{/snippet}
		</DropdownMenu.Trigger>
		<DropdownMenu.Content
			align="start"
			side="right"
			class="w-72"
			onkeydown={onmenukey}
			data-testid="new-menu"
		>
			<DropdownMenu.Label class="truncate text-xs font-normal text-muted-foreground"
				>{title}</DropdownMenu.Label
			>
			{#each rows as row (row.key)}
				{#if row.line}<DropdownMenu.Separator />{/if}
				{#if row.key === 't' && shells.length > 1}
					<DropdownMenu.Sub>
						<DropdownMenu.SubTrigger
							class="gap-2.5 px-2 py-1.5"
							data-testid="new-{row.key}"
							{...needs(row.needs)}
						>
							{@render what(row, 'A shell on one of your machines')}
						</DropdownMenu.SubTrigger>
						<DropdownMenu.SubContent class="w-52">
							{#each shells as host (host)}
								<DropdownMenu.Item
									class="px-2 py-1.5"
									onSelect={() => {
										shell(host);
									}}
								>
									{host}
									{#if host === live.here}<span class="ml-auto text-xs text-muted-foreground"
											>this device</span
										>{/if}
								</DropdownMenu.Item>
							{/each}
						</DropdownMenu.SubContent>
					</DropdownMenu.Sub>
				{:else}
					<DropdownMenu.Item
						class="gap-2.5 px-2 py-1.5"
						disabled={row.off}
						data-testid="new-{row.key}"
						onSelect={() => pick(row)}
						{...needs(row.needs)}
					>
						{@render what(row, row.about)}
					</DropdownMenu.Item>
				{/if}
			{/each}
		</DropdownMenu.Content>
	</DropdownMenu.Root>
{/if}

{#snippet what(row: Row, about: string)}
	<row.icon class="opacity-70" />
	<span class="flex min-w-0 flex-1 flex-col">
		<span class="font-medium">{row.label}</span>
		<span class="truncate text-xs text-muted-foreground">{about}</span>
	</span>
	<kbd class="hidden rounded border px-1 font-mono text-[10px] text-muted-foreground md:inline"
		>{row.key}</kbd
	>
{/snippet}
