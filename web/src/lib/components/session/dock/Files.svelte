<script lang="ts">
	// The files of the session: one large, with the panel's players, and
	// under it all there are. What Claude showed and what you sent come
	// first; what Claude only looked at is asked for.
	import { tick } from 'svelte';
	import ArrowDownToLineIcon from '@lucide/svelte/icons/download';
	import FileIcon from '@lucide/svelte/icons/file';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import FilmIcon from '@lucide/svelte/icons/film';
	import ImageIcon from '@lucide/svelte/icons/image';
	import ImageOffIcon from '@lucide/svelte/icons/image-off';
	import MessageSquareIcon from '@lucide/svelte/icons/message-square';
	import MusicIcon from '@lucide/svelte/icons/music';
	import type { Attachment } from '#lib/api/types.js';
	import AudioPlayer from '#lib/components/player/AudioPlayer.svelte';
	import VideoPlayer from '#lib/components/player/VideoPlayer.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { fmtBytes, fmtStamp } from '#lib/format.js';
	import { langOf } from '#lib/harness.js';
	import { mediaOf } from '#lib/lightbox.js';
	import { useMedia } from '#lib/media.svelte.js';
	import { usePromptFiles } from '#lib/prompt-files.svelte.js';
	import { files } from '#lib/session-files.svelte.js';
	import { told } from '#lib/told.svelte.js';
	import { cn } from '#lib/utils.js';
	import CodeBlock from '../CodeBlock.svelte';
	import type { Convo } from '../convo.svelte.js';

	let { convo }: { convo: Convo } = $props();

	const prompt = usePromptFiles();
	/** How much of a text is fetched to show. */
	const HEAD = 64 * 1024;

	const KINDS = {
		all: 'All',
		image: 'Pictures',
		play: 'Video and sound',
		file: 'Others'
	} as const;
	type Only = keyof typeof KINDS;
	const FROM = { shown: 'Claude showed it', panel: 'You sent it', seen: 'Claude looked at it' };
	const ICON = { image: ImageIcon, video: FilmIcon, audio: MusicIcon, file: FileIcon };

	const kindOf = (a: Attachment): Only =>
		a.kind === 'video' || a.kind === 'audio' ? 'play' : a.kind === 'image' ? 'image' : 'file';
	const own = $derived(files.rows.filter((a) => a.source !== 'seen'));
	const looked = $derived(files.rows.filter((a) => a.source === 'seen'));
	let only = $state<Only>('all');
	let more = $state<boolean | null>(null);
	/** Those looked at are in the list: asked for, or there is nothing else. */
	const withSeen = $derived(more ?? !own.length);
	const listed = $derived(withSeen ? files.rows : own);
	const shown = $derived(only === 'all' ? listed : listed.filter((a) => kindOf(a) === only));
	const pictures = $derived(shown.filter((a) => a.kind === 'image'));
	const others = $derived(shown.filter((a) => a.kind !== 'image'));
	const now = $derived(files.rows.find((a) => a.id === files.picked) ?? own[0] ?? looked[0]);
	const isText = $derived(now?.kind === 'file' && now.mime.startsWith('text/'));

	const media = useMedia();
	/** Over the page, going through what is listed here in its order. */
	const large = (id: string, click?: MouseEvent) => media.openIn(() => mediaOf(shown), id, click);

	/** What the first of two clicks picked: the second opens it, the list may have moved by then. */
	let clicked = '';
	const second = (e: MouseEvent) => {
		if (e.detail !== 2 || !clicked) return false;
		e.preventDefault();
		e.stopPropagation();
		return true;
	};

	const VISIBLE = 24;
	let all = $state(false);
	let gone = $state<Record<string, true>>({});
	let text = $state<{ id: string; body: string } | null>(null);
	$effect(() => {
		const a = now;
		if (!a?.url || !isText || text?.id === a.id) return;
		fetch(a.url, { headers: { Range: `bytes=0-${HEAD - 1}` } })
			.then((r) => (r.ok ? r.text() : Promise.reject()))
			.then((body) => (text = { id: a.id, body }))
			.catch(() => (gone[a.id] = true));
	});

	/** A link that ran out is asked for again, once; then the file is gone. */
	const renewed: Record<string, true> = {};
	function lost(id: string) {
		if (renewed[id]) return void (gone[id] = true);
		renewed[id] = true;
		files.renew().catch(() => {});
	}

	/** Brings the place in the chat into view where the file came up. */
	async function inChat(a: Attachment) {
		if ((convo.exchanges[0]?.at ?? 0) > a.created_at) await convo.reach(a.created_at);
		const at = () => {
			for (const ex of convo.exchanges) {
				if (ex.prompt?.includes(a.id)) return `ex-${ex.id}`;
				for (const i of ex.items) {
					if (i.kind === 'shown' && i.file === a.id) return `it-${i.id}`;
					if (i.kind === 'tool' && i.pictures?.some((p) => p.id === a.id)) return `ex-${ex.id}`;
				}
			}
			return null;
		};
		const id = at();
		await tick();
		const el = id && document.getElementById(id);
		if (el) el.scrollIntoView({ block: 'center', behavior: 'smooth' });
		else told.say('It is not in what the hub kept of the chat.');
	}
</script>

{#if !files.rows.length}
	<p class="text-sm text-muted-foreground">
		No files yet. What you attach and what Claude shows you will be here.
	</p>
{:else}
	<div
		class="@container flex flex-col gap-3"
		data-testid="files"
		onmousedowncapture={second}
		onclickcapture={(e) => {
			if (second(e)) large(clicked);
			clicked = '';
		}}
		onplaycapture={() => (files.playing = true)}
		onpausecapture={() => (files.playing = false)}
		onendedcapture={() => (files.playing = false)}
	>
		{#if now}
			<figure class="flex min-w-0 flex-col gap-1.5" data-testid="files-now">
				{#if gone[now.id]}
					<div
						class="flex items-center gap-2 rounded-lg border border-dashed px-3 py-6 text-sm text-muted-foreground"
					>
						<ImageOffIcon class="size-4 shrink-0" /> The hub no longer has this file.
					</div>
				{:else if now.kind === 'image'}
					<!-- NOTE: one height for every picture, or the list moves under the pointer -->
					<a
						href={now.url}
						target="_blank"
						rel="noopener noreferrer"
						class="flex aspect-[4/3] max-h-[50vh] w-full cursor-zoom-in items-center justify-center overflow-hidden rounded-lg border bg-muted/50"
						title="Look at it large; the arrows go on to the others"
						data-testid="files-large"
						onclick={(e) => large(now.id, e)}
						><img
							src={now.url}
							alt={now.caption ?? now.name}
							class="size-full object-contain"
							onerror={() => lost(now.id)}
						/></a
					>
				{:else if now.kind === 'video' && now.url}
					<VideoPlayer
						src={now.url}
						name={now.name}
						id={now.id}
						onstill={prompt?.take}
						onproblem={(p) => p === 'gone' && lost(now.id)}
						testid="files-video"
						class="border"
					/>
				{:else if now.kind === 'audio' && now.url}
					<AudioPlayer
						src={now.url}
						name={now.name}
						id={now.id}
						bytes={now.bytes}
						onproblem={(p) => p === 'gone' && lost(now.id)}
						class="w-full rounded-lg border bg-card p-2"
					/>
				{:else if isText && text?.id === now.id}
					<CodeBlock
						code={text.body}
						lang={langOf(now.name)}
						class="my-0"
						bodyClass="max-h-[50vh]"
					/>
				{:else}
					<div class="flex items-center gap-2 rounded-lg border bg-card px-3 py-4 text-sm">
						<FileTextIcon class="size-5 shrink-0 text-muted-foreground" />
						{now.name}
					</div>
				{/if}
				<figcaption class="flex min-w-0 flex-col gap-0.5 text-sm">
					<span class="flex min-w-0 items-center gap-2">
						<span class="min-w-0 truncate font-medium" title={String(now.metadata.path ?? now.name)}
							>{now.name}</span
						>
						<span class="ml-auto flex shrink-0">
							<Button
								variant="ghost"
								size="icon-xs"
								aria-label="Show it in the chat"
								title="Show it in the chat"
								onclick={() => inChat(now)}><MessageSquareIcon /></Button
							>
							<Button
								variant="ghost"
								size="icon-xs"
								href={now.url}
								download={now.name}
								aria-label="Download"
								title="Download"><ArrowDownToLineIcon /></Button
							>
						</span>
					</span>
					{#if now.caption}<span>{now.caption}</span>{/if}
					<span class="text-xs text-muted-foreground"
						>{FROM[now.source]} · {fmtStamp(now.created_at)} · {fmtBytes(now.bytes)}</span
					>
				</figcaption>
			</figure>
		{/if}

		{#if files.rows.length > 1}
			<div class="flex flex-wrap items-center gap-1 border-t pt-2 text-xs text-muted-foreground">
				{#each Object.entries(KINDS) as [k, name] (k)}
					{@const n = k === 'all' ? listed.length : listed.filter((a) => kindOf(a) === k).length}
					{#if n && (k === 'all' || n < listed.length)}
						<button
							type="button"
							class="rounded-full border px-2 py-0.5 tabular-nums {only === k
								? 'border-foreground bg-foreground text-background'
								: 'hover:bg-accent/50 hover:text-foreground'}"
							aria-pressed={only === k}
							onclick={() => (only = k as Only)}>{name} {n}</button
						>
					{/if}
				{/each}
				{#if looked.length && own.length}
					<label class="ml-auto flex items-center gap-1.5">
						<input
							type="checkbox"
							class="accent-foreground"
							checked={withSeen}
							onchange={(e) => (more = e.currentTarget.checked)}
						/>
						{looked.length} Claude looked at
					</label>
				{/if}
			</div>
			{#if others.length}
				<ul class="-mx-1 flex flex-col">
					{#each all ? others : others.slice(0, VISIBLE) as a (a.id)}
						{@const Icon = ICON[a.kind]}
						<li>
							<button
								type="button"
								class={cn(
									'flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1 text-left text-[0.8125rem] hover:bg-foreground/[0.05]',
									now?.id === a.id && 'bg-sidebar-accent hover:bg-sidebar-accent'
								)}
								onclick={() => (files.picked = a.id)}
							>
								<Icon class="size-3.5 shrink-0 text-muted-foreground" />
								<span class="min-w-0 truncate">{a.name}</span>
								<span class="ml-auto shrink-0 text-xs text-muted-foreground tabular-nums"
									>{a.source === 'panel' ? 'yours · ' : ''}{fmtBytes(a.bytes)}</span
								>
							</button>
						</li>
					{/each}
				</ul>
			{/if}
			{#if pictures.length}
				<ul class="grid grid-cols-3 gap-1.5 @md:grid-cols-4 @2xl:grid-cols-6">
					{#each all ? pictures : pictures.slice(0, VISIBLE) as a (a.id)}
						<li>
							<button
								type="button"
								id="file-{a.id}"
								class="flex aspect-[4/3] w-full items-center justify-center overflow-hidden rounded-md border bg-muted/60 {now?.id ===
								a.id
									? 'ring-2 ring-foreground'
									: 'hover:border-foreground/40'}"
								title="{a.name}: {FROM[a.source]}, {fmtStamp(a.created_at)}"
								onclick={() => {
									if (now?.id === a.id) return large(a.id);
									files.picked = clicked = a.id;
								}}
							>
								{#if gone[a.id]}<ImageOffIcon class="size-4 text-muted-foreground" />
								{:else}<img
										src={a.url}
										alt={a.name}
										loading="lazy"
										class="size-full object-cover"
										onerror={() => lost(a.id)}
									/>{/if}
							</button>
						</li>
					{/each}
				</ul>
			{/if}
			{#if !all && Math.max(pictures.length, others.length) > VISIBLE}
				<Button variant="ghost" size="sm" onclick={() => (all = true)}
					>All {shown.length} files</Button
				>
			{/if}
		{/if}
	</div>
{/if}
