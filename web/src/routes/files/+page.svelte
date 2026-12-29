<script lang="ts">
	// Files: everything attached to prompts, and what Claude showed, while
	// the hub keeps it, with what all files take of the quota. What Claude
	// only looked at is in its chats and counted here. Each file shows where it came from, how
	// big it is and when the hub drops it; Keep pins it past that, Delete
	// takes it away now. The kind and the search are in the address. A
	// picture or a video opens over the page, and from there the others the
	// page shows; its tile stays a link, for a new tab. A recording plays in
	// its tile.
	// TODO: loads and filters the whole list; it is paged on the hub like every other with
	// ccdash--files-a-dedicated-redesign-the-list-paged-on-the-hub-like-every-othe
	import DownloadIcon from '@lucide/svelte/icons/download';
	import FileIcon from '@lucide/svelte/icons/file';
	import PinIcon from '@lucide/svelte/icons/pin';
	import PinOffIcon from '@lucide/svelte/icons/pin-off';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import VideoIcon from '@lucide/svelte/icons/video';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square';
	import { goto } from '$app/navigation';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import {
		deleteAttachment,
		fetchAttachments,
		pinAttachment,
		type Attachment,
		type Attachments
	} from '#lib/api/index.js';
	import { forget } from '#lib/attachments.svelte.js';
	import AudioPlayer from '#lib/components/player/AudioPlayer.svelte';
	import Lightbox from '#lib/components/app/Lightbox.svelte';
	import Meter from '#lib/components/app/Meter.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import type { Menu, MenuItem } from '#lib/menu.js';
	import { newTab } from '#lib/menu-links.js';
	import { told } from '#lib/told.svelte.js';
	import { kindOf, KINDS, matching } from '#lib/files.js';
	import { fmtBytes, fmtDate, fmtDuration, plural } from '#lib/format.js';
	import { mediaOf } from '#lib/lightbox.js';
	import { live } from '#lib/live/store.svelte.js';
	import { label } from '#lib/session.js';
	import { ViewState } from '#lib/view.svelte.js';

	const MIB = 1024 * 1024;
	const DAY_MS = 86_400_000;

	let data = $state<Attachments | null>(null);
	let error = $state('');
	/** The file asked to be deleted, until confirmed or left. */
	let confirming = $state<string | null>(null);

	const view = new ViewState('files', { kind: '', q: '' });
	const kind = $derived(kindOf(view.value.kind));
	const shown = $derived(matching(data?.attachments ?? [], kind, view.value.q));
	let viewer = $state<Lightbox>();
	const quota = $derived((data?.limits.quota_mb ?? 0) * MIB);
	const used = $derived(data && quota ? (data.total_bytes / quota) * 100 : 0);

	async function load() {
		try {
			data = await fetchAttachments({ source: ['panel', 'shown'] });
			error = '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	$effect(() => {
		if (live.ready) load();
	});

	async function act(run: () => Promise<unknown>) {
		try {
			await run();
			await load();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else told.say((e as Error).message, true);
		}
	}

	function remove(a: Attachment) {
		confirming = null;
		act(async () => {
			await deleteAttachment(a.id);
			forget(a.id);
		});
	}

	const keep = (a: Attachment) => act(() => pinAttachment(a.id, !a.pinned));

	// NOTE: no "Copy link": the file's opens without a token for a while
	function menuOf(a: Attachment): Menu {
		const { url, session } = a;
		const why = access.why('attachments:write');
		const see: MenuItem[] = url
			? [
					newTab(url),
					{ id: 'download', label: 'Download', icon: DownloadIcon, href: url, download: a.name }
				]
			: [];
		if (session && live.sessions.has(session))
			see.push({
				id: 'session',
				label: 'Open its session',
				icon: MessageSquareIcon,
				run: () => goto(`/sessions/${session}`)
			});
		return {
			label: a.name,
			href: url,
			groups: [
				see,
				[
					{
						id: 'keep',
						label: a.pinned ? 'Unkeep' : 'Keep',
						about: a.pinned
							? 'The hub drops it when its time comes'
							: 'Past its time and the quota, until you delete it',
						icon: a.pinned ? PinOffIcon : PinIcon,
						why,
						run: () => keep(a)
					}
				],
				[
					{
						id: 'delete',
						label: 'Delete…',
						icon: Trash2Icon,
						destructive: true,
						why,
						run: () => (confirming = a.id)
					}
				]
			]
		};
	}

	function fate(a: Attachment): string {
		if (a.pinned) return 'kept until you delete it';
		if (!a.expires_at) return 'kept while there is room';
		const left = a.expires_at - live.now;
		return left > DAY_MS
			? `dropped in ${plural(Math.floor(left / DAY_MS), 'day')}`
			: left > 0
				? `dropped in ${fmtDuration(left)}`
				: 'dropped at the next look';
	}

	function from(a: Attachment): string {
		if (!a.session) return 'no session';
		const s = live.sessions.get(a.session);
		return s ? label(s) : `session ${a.session.slice(0, 8)}`;
	}
</script>

<div class="mx-auto flex max-w-6xl flex-col gap-4 p-3 sm:p-4">
	<header class="flex flex-col gap-2">
		<div class="flex flex-wrap items-baseline gap-x-3 gap-y-1">
			<h2 class="text-lg font-semibold">Files</h2>
			{#if data}
				<span class="text-sm text-muted-foreground">
					{plural(data.attachments.length, 'file')} · {fmtBytes(data.total_bytes)}{quota
						? ` of ${fmtBytes(quota)}`
						: ''}
				</span>
				{#if quota}<Meter pct={used} label="of the quota" />{/if}
			{/if}
		</div>
		<p class="max-w-3xl text-xs text-muted-foreground">
			What you attached to prompts, and what Claude showed you: a session's machine fetches an
			attached file from here when the prompt reaches it.
			{#if data?.others}
				{plural(data.others, 'picture')} Claude looked at {data.others === 1 ? 'is' : 'are'} in the chats
				and not in this list.
			{/if}
			{#if data}
				{data.limits.retention_days
					? `The hub drops a file ${plural(data.limits.retention_days, 'day')} after its upload unless you keep it`
					: 'The hub keeps files until you delete them'}{quota
					? '; when the store is full the oldest unkept ones go first.'
					: '.'}
				Up to {data.limits.max_image_mb} MB a picture, {data.limits.max_audio_mb} MB a recording,
				{data.limits.max_video_mb} MB a video, {data.limits.max_file_mb} MB anything else.
			{/if}
		</p>
		<div class="flex flex-wrap items-center gap-2">
			<div class="inline-flex w-fit gap-0.5 rounded-lg bg-muted p-[3px] text-sm" role="group">
				{#each KINDS as [value, name] (value)}
					<button
						type="button"
						class="rounded-md px-2.5 py-1 {kind === value
							? 'bg-background font-medium shadow-sm'
							: 'text-muted-foreground hover:text-foreground'}"
						aria-pressed={kind === value}
						data-testid="files-kind"
						data-kind={value || 'all'}
						onclick={() => (view.value.kind = value)}>{name}</button
					>
				{/each}
			</div>
			<Input
				bind:value={view.value.q}
				type="search"
				placeholder="Find by name…"
				aria-label="Find a file by name"
				class="h-8 max-w-56"
				data-testid="files-search"
			/>
		</div>
		{#if error}<p class="text-sm text-critical" role="alert">{error}</p>{/if}
	</header>

	{#if !data && !error}
		<p class="text-sm text-muted-foreground">Loading…</p>
	{:else if data && !shown.length}
		<p
			class="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground"
			data-testid="files-none"
		>
			{#if data.attachments.length}
				No file matches.
			{:else}
				Nothing is kept. Attach a photo or a file to a prompt with the + in a session's message
				field, or paste a screenshot into it.
			{/if}
		</p>
	{:else}
		<ul class="grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-3">
			{#each shown as a (a.id)}
				<li
					class="flex min-w-0 flex-col overflow-hidden rounded-lg border bg-card data-menu-open:border-ring"
					data-testid="file"
					data-kind={a.kind}
					{@attach contextMenu(() => menuOf(a))}
				>
					{#if a.kind === 'audio' && a.url}
						<div id="file-{a.id}" class="flex h-36 items-center bg-muted px-3">
							<AudioPlayer src={a.url} name={a.name} id={a.id} bytes={a.bytes} class="w-full" />
						</div>
					{:else}
						<a
							id="file-{a.id}"
							href={a.url}
							target="_blank"
							rel="noopener noreferrer"
							class="flex h-36 items-center justify-center bg-muted outline-ring focus-visible:outline-2 focus-visible:-outline-offset-2"
							title="Open {a.name}"
							data-testid="file-open"
							onclick={(e) => viewer?.open(a.id, e)}
						>
							{#if a.kind === 'image'}
								<img src={a.url} alt={a.name} loading="lazy" class="size-full object-contain" />
							{:else if a.kind === 'video'}
								<VideoIcon class="size-8 text-muted-foreground" />
							{:else}
								<FileIcon class="size-8 text-muted-foreground" />
							{/if}
						</a>
					{/if}
					<div class="flex min-w-0 flex-col gap-0.5 p-2.5">
						<span class="truncate text-sm font-medium" title={a.name}>{a.name}</span>
						<span class="truncate text-xs text-muted-foreground">
							{fmtBytes(a.bytes)} · {fmtDate(a.created_at)} ·
							{#if a.session && live.sessions.has(a.session)}
								<a class="underline" href="/sessions/{a.session}">{from(a)}</a>
							{:else}{from(a)}{/if}
						</span>
						<span class="text-xs {a.pinned ? 'text-your-turn' : 'text-muted-foreground'}">
							{a.source === 'shown' ? 'Shown by Claude' : a.fetched_at ? 'Sent' : 'Never sent'} · {fate(
								a
							)}
						</span>
					</div>
					<div class="mt-auto flex items-center gap-1 border-t px-1.5 py-1">
						{#if confirming === a.id}
							<span class="px-1 text-xs">Delete it for good?</span>
							<Button
								variant="destructive"
								size="xs"
								class="ml-auto"
								needs="attachments:write"
								onclick={() => remove(a)}>Delete</Button
							>
							<Button variant="ghost" size="xs" onclick={() => (confirming = null)}>Keep</Button>
						{:else}
							<Button
								variant="ghost"
								size="xs"
								aria-pressed={a.pinned}
								title={a.pinned
									? 'Let the hub drop it when its time comes'
									: 'Keep it past its time and the quota'}
								needs="attachments:write"
								onclick={() => keep(a)}
							>
								{#if a.pinned}<PinOffIcon /> Unkeep{:else}<PinIcon /> Keep{/if}
							</Button>
							<Button variant="ghost" size="xs" href={a.url} download={a.name}>
								<DownloadIcon /> Download
							</Button>
							<Button
								variant="ghost"
								size="icon-xs"
								class="ml-auto text-critical"
								aria-label="Delete {a.name}"
								title="Delete"
								needs="attachments:write"
								onclick={() => (confirming = a.id)}
							>
								<Trash2Icon />
							</Button>
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	{/if}
</div>

<Lightbox
	bind:this={viewer}
	items={mediaOf(shown)}
	anchor={(id) => document.getElementById(`file-${id}`)}
/>
