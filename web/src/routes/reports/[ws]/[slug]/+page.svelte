<script lang="ts">
	// A report: the framed document filling the page, with its note (the
	// abstract, where it came from) in a drawer beside it; Download keeps
	// the HTML file to send on, Open shows it in a tab of its own.
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import ArchiveIcon from '@lucide/svelte/icons/archive';
	import ArchiveRestoreIcon from '@lucide/svelte/icons/archive-restore';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
	import PanelRightIcon from '@lucide/svelte/icons/panel-right';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import { Unauthorized } from '#lib/api/client.js';
	import {
		fetchNote,
		fetchReportFile,
		mintReportView,
		putNote,
		type NotePage
	} from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import ReportFrame from '#lib/components/reports/ReportFrame.svelte';
	import StatusBadge from '#lib/components/notes/StatusBadge.svelte';
	import Prose from '#lib/components/session/Prose.svelte';
	import { fmtBytes, fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { noteHref, projectHref } from '#lib/notes.js';
	import { notePanel } from '#lib/notepanel.svelte.js';
	import InBar from '#lib/components/shell/InBar.svelte';
	import { shell } from '#lib/shell.svelte.js';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import type { MenuItem } from '#lib/menu.js';
	import FolderKanbanIcon from '@lucide/svelte/icons/folder-kanban';
	import { access } from '#lib/access.svelte.js';
	import { goto } from '$app/navigation';

	const ws = $derived(page.params.ws!);
	const slug = $derived(page.params.slug!);

	let note = $state<NotePage | null>(null);
	let error = $state('');
	let reload = $state(0);
	let aside = $state(false);
	let busy = $state('');
	let actionError = $state('');

	async function load() {
		const target = `${ws}/${slug}`;
		try {
			const n = await fetchNote(ws, slug);
			if (`${ws}/${slug}` !== target) return;
			if (n.kind !== 'report') {
				error = `${slug} is a ${n.kind}, not a report`;
				return;
			}
			note = n;
			error = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	$effect(() => {
		void ws;
		void slug;
		untrack(() => {
			note = null;
			error = '';
			load();
		});
	});

	// a new version published: the note and the frame follow
	$effect(() => {
		const changed = live.notes;
		untrack(() => {
			if (changed.n && changed.workspace === ws) {
				load().then(() => reload++);
			}
		});
	});

	async function run(what: string, action: () => Promise<void>) {
		busy = what;
		actionError = '';
		try {
			await action();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else actionError = (e as Error).message;
		} finally {
			busy = '';
		}
	}

	const download = () =>
		run('download', async () => {
			const blob = await fetchReportFile(ws, slug);
			const link = document.createElement('a');
			link.href = URL.createObjectURL(blob);
			link.download = `${slug}.html`;
			link.click();
			URL.revokeObjectURL(link.href);
		});

	const openTab = () =>
		run('open', async () => {
			const { url } = await mintReportView(ws, slug);
			window.open(url, '_blank', 'noopener');
		});

	/** Archived reports leave the lists; the file stays. */
	const setArchived = (archived: boolean) =>
		run('archive', async () => {
			const v = note!;
			await putNote(ws, slug, {
				kind: v.kind,
				title: v.title,
				body: v.body,
				summary: v.summary,
				project: v.project,
				status: archived ? 'archived' : 'active',
				extra: v.extra,
				base_version: v.version
			});
			await load();
		});

	const bytes = $derived(typeof note?.extra.bytes === 'number' ? note.extra.bytes : null);
	const host = $derived(typeof note?.extra.host === 'string' ? note.extra.host : null);
	const path = $derived(typeof note?.extra.path === 'string' ? note.extra.path : null);
	const made = $derived(typeof note?.extra.date === 'string' ? note.extra.date : null);
	const archived = $derived(note?.status === 'archived');

	const actions = (): MenuItem[][] => [
		[
			{
				id: 'alone',
				label: 'Open the report by itself',
				icon: ExternalLinkIcon,
				why: note ? null : 'Not loaded yet',
				run: openTab
			},
			{ id: 'again', label: 'Load again', icon: RefreshCwIcon, run: () => reload++ },
			{
				id: 'project',
				label: note?.project ? `Go to ${note.project}` : 'Go to its workspace',
				icon: FolderKanbanIcon,
				why: note ? null : 'Not loaded yet',
				run: () => note && goto(projectHref(note.workspace, note.project))
			}
		],
		[
			{
				id: 'archive',
				label: archived ? 'Restore' : 'Archive',
				about: archived ? 'Back into the lists' : 'Out of the lists; the file stays',
				icon: archived ? ArchiveRestoreIcon : ArchiveIcon,
				why:
					access.why('notes:write') ??
					(!note ? 'Not loaded yet' : busy ? 'The last change is being saved' : null),
				run: () => setArchived(!archived)
			}
		]
	];
</script>

<svelte:head>
	<title>{note?.title ?? 'Report'} · Reports · ccdash</title>
</svelte:head>

<div class="flex h-full min-h-0 flex-col">
	{#snippet mark()}
		{#if note && note.status !== 'active'}<StatusBadge {note} />{/if}
	{/snippet}
	{#snippet figure()}
		{#if note}
			<a class="hover:underline" href={projectHref(note.workspace, note.project)}
				>{live.wsName(note.workspace)}{note.project ? ` / ${note.project}` : ''}</a
			>
			· {fmtStamp(note.updated_at)}
			{#if made}· made {made}{/if}
			{#if bytes !== null}· {fmtBytes(bytes)}{/if}
			{#if host}· from {host}{/if}
			{#if note.version > 1}· v{note.version}{/if}
		{/if}
	{/snippet}
	<div class={shell.phone ? 'flex flex-col gap-1 border-b px-3 py-2' : 'contents'}>
		<PageHead
			title={note?.title ?? slug}
			crumbs={[{ label: 'Reports', href: '/reports' }]}
			{mark}
			{figure}
			{actions}
			scoped={false}
		/>
		<InBar place="main">
			<span class="flex items-center gap-2">
				{#if actionError}<span class="text-xs text-critical" role="alert">{actionError}</span>{/if}
				<Button
					variant="outline"
					size="sm"
					class="h-8"
					onclick={download}
					disabled={!note || busy === 'download'}
					title="Keep the HTML file, to send on"
				>
					<DownloadIcon /> Download
				</Button>
			</span>
		</InBar>
		<InBar place="end">
			<Button
				variant={aside ? 'secondary' : 'ghost'}
				size={shell.phone ? 'icon' : 'icon-sm'}
				aria-pressed={aside}
				onclick={() => (aside = !aside)}
				aria-label="The abstract"
				title="The abstract"
			>
				<PanelRightIcon />
			</Button>
		</InBar>
	</div>
	{#if error}
		<p class="p-4 text-sm text-critical" role="alert">{error}</p>
	{:else}
		<div class="flex min-h-0 flex-1">
			<div class="min-h-0 min-w-0 flex-1">
				<ReportFrame {ws} {slug} {reload} />
			</div>
			{#if aside}
				<aside class="flex w-full max-w-sm flex-col gap-3 overflow-y-auto border-l p-4 text-sm">
					{#if !note}
						<p class="text-muted-foreground">Loading…</p>
					{:else}
						<h3 class="text-xs font-semibold text-muted-foreground uppercase">Abstract</h3>
						{#if note.summary}<p class="text-muted-foreground italic">{note.summary}</p>{/if}
						<Prose html={note.html} onnote={(target) => notePanel.show(ws, target)} />
						<dl class="grid grid-cols-[max-content_1fr] gap-x-3 gap-y-1 text-xs">
							<dt class="text-muted-foreground">Slug</dt>
							<dd><code class="font-mono">{note.slug}</code></dd>
							<dt class="text-muted-foreground">Published</dt>
							<dd>{fmtStamp(note.updated_at)}</dd>
							{#if host}<dt class="text-muted-foreground">From</dt>
								<dd>{host}</dd>{/if}
							{#if made}<dt class="text-muted-foreground">Made</dt>
								<dd>{made}</dd>{/if}
							{#if path}<dt class="text-muted-foreground">Was at</dt>
								<dd class="font-mono break-all">{path}</dd>{/if}
							{#if bytes !== null}<dt class="text-muted-foreground">Size</dt>
								<dd>{fmtBytes(bytes)}</dd>{/if}
							{#if note.created_by}<dt class="text-muted-foreground">Session</dt>
								<dd>
									<a class="hover:underline" href="/sessions/{note.created_by}"
										>{note.created_by.slice(0, 8)}</a
									>
								</dd>{/if}
						</dl>
						<div class="flex flex-wrap gap-2 border-t pt-3">
							<Button size="sm" variant="outline" href={noteHref(ws, slug)}>The note</Button>
							<Button
								size="sm"
								variant="ghost"
								href="{projectHref(ws, note.project)}?tab=graph&note={encodeURIComponent(slug)}"
								>In the graph</Button
							>
						</div>
					{/if}
				</aside>
			{/if}
		</div>
	{/if}
</div>
