<script lang="ts">
	// A file Claude showed (`file_show`, SendUserFile): a picture large,
	// a video or a recording with the panel's player, a text's first lines, and
	// anything else as a chip to download; Claude's words about it below.
	import DownloadIcon from '@lucide/svelte/icons/download';
	import FileIcon from '@lucide/svelte/icons/file';
	import FileOutputIcon from '@lucide/svelte/icons/file-output';
	import ImageOffIcon from '@lucide/svelte/icons/image-off';
	import AudioPlayer from '#lib/components/player/AudioPlayer.svelte';
	import VideoPlayer from '#lib/components/player/VideoPlayer.svelte';
	import type { Attachment, Item } from '#lib/api/types.js';
	import { fmtBytes, fmtStamp } from '#lib/format.js';
	import { langOf } from '#lib/harness.js';
	import { useMedia } from '#lib/media.svelte.js';
	import { usePromptFiles } from '#lib/prompt-files.svelte.js';
	import CodeBlock from './CodeBlock.svelte';

	let { item }: { item: Extract<Item, { kind: 'shown' }> } = $props();

	/** How much of a text is fetched to show. */
	const HEAD = 64 * 1024;
	const FOLDED = 20;

	const media = useMedia();
	const prompt = usePromptFiles();
	const row = $derived(media.rows[item.file]);
	const isText = $derived(row?.kind === 'file' && row.mime.startsWith('text/'));
	let text = $state<string | null>(null);
	let all = $state(false);
	let renewed = false;

	const lines = $derived(text?.split('\n') ?? []);
	const cut = $derived(Boolean(row && row.bytes > HEAD));
	const body = $derived(all ? (text ?? '') : lines.slice(0, FOLDED).join('\n'));

	$effect(() => media.want(item.file, item.at));

	$effect(() => {
		if (!isText || !row?.url || text !== null) return;
		head(row).then(
			(t) => (text = t),
			() => {}
		);
	});

	async function head(a: Attachment): Promise<string> {
		const res = await fetch(a.url!, { headers: { Range: `bytes=0-${HEAD - 1}` } });
		if (!res.ok) throw new Error(`the hub answered ${res.status}`);
		const t = await res.text();
		// NOTE: the last line may be cut in the middle, even of a character
		return a.bytes > HEAD ? t.slice(0, t.lastIndexOf('\n') + 1 || undefined) : t;
	}

	function onerror() {
		if (renewed) return;
		renewed = true;
		media.renew(item.file);
	}
</script>

<figure class="flex max-w-full min-w-0 flex-col items-start gap-1" data-testid="shown-file">
	<span class="flex items-center gap-1 text-xs text-muted-foreground">
		<FileOutputIcon class="size-3.5" />
		Showed a file · {fmtStamp(item.at)}
	</span>
	{#if row === undefined}
		<div class="h-32 w-56 max-w-full animate-pulse rounded-lg bg-muted" aria-label="Loading"></div>
	{:else if row === null}
		<div
			class="flex items-center gap-2 rounded-lg border border-dashed px-3 py-2 text-xs text-muted-foreground"
			data-testid="shown-gone"
		>
			<ImageOffIcon class="size-4 shrink-0" />
			{item.name}: the hub no longer keeps it
		</div>
	{:else if row.kind === 'image'}
		<a
			id="media-{row.id}"
			href={row.url}
			target="_blank"
			rel="noopener noreferrer"
			class="max-w-full overflow-hidden rounded-lg border bg-muted outline-ring focus-visible:outline-2"
			title={row.name}
			data-testid="shown-image"
			onclick={(e) => media.open(row.id, e)}
		>
			<img
				src={row.url}
				alt={item.caption ?? row.name}
				loading="lazy"
				class="max-h-96 max-w-full object-contain"
				{onerror}
			/>
		</a>
	{:else if row.kind === 'audio' && row.url}
		<AudioPlayer
			src={row.url}
			name={row.name}
			id={row.id}
			bytes={row.bytes}
			onproblem={(problem) => problem === 'gone' && onerror()}
			class="w-96 max-w-full rounded-lg border bg-card p-2"
		/>
	{:else if row.kind === 'video' && row.url}
		<VideoPlayer
			src={row.url}
			name={row.name}
			id={row.id}
			onstill={prompt?.take}
			onproblem={(problem) => problem === 'gone' && onerror()}
			testid="shown-video"
			class="border"
		/>
	{:else if isText && text}
		<div class="w-full min-w-0" data-testid="shown-text">
			<CodeBlock code={body} lang={langOf(row.name)} class="my-0" bodyClass="max-h-[70dvh]" />
			{#if lines.length > FOLDED && !all}
				<button
					type="button"
					class="mt-1 text-xs text-muted-foreground underline"
					onclick={() => (all = true)}
				>
					Show {cut ? 'more of it' : 'all of it'}
				</button>
			{:else if cut}
				<p class="mt-1 text-xs text-muted-foreground">
					The first {fmtBytes(HEAD)} of it; download it for the rest.
				</p>
			{/if}
		</div>
	{:else}
		<a
			href={row.url}
			download={row.name}
			class="flex max-w-full items-center gap-2 rounded-lg border bg-card px-3 py-2 text-sm hover:bg-accent/50"
			data-testid="shown-chip"
		>
			<FileIcon class="size-4 shrink-0 text-muted-foreground" />
			<span class="truncate">{row.name}</span>
		</a>
	{/if}
	<figcaption class="flex max-w-full flex-col gap-0.5 text-sm">
		{#if item.caption}<span data-testid="shown-caption">{item.caption}</span>{/if}
		{#if row}
			<span class="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
				<span class="break-all" title={String(row.metadata.path ?? row.name)}>{row.name}</span>
				<span>{fmtBytes(row.bytes)}</span>
				<a
					class="inline-flex items-center gap-1 underline-offset-2 hover:underline"
					href={row.url}
					download={row.name}><DownloadIcon class="size-3" /> Download</a
				>
			</span>
		{/if}
	</figcaption>
</figure>
