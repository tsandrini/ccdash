<script lang="ts">
	// The files of a version being written, one at a time in the composer's
	// field (`PromptField` as a plain text: the device's vim keys and looks,
	// the formatting bar with its preview, Expand, note links, dictation).
	// An instruction is its one file. A skill has files beside its
	// SKILL.md: added by a path or from the device, renamed, marked as
	// runnable, taken out. A file that is not text is kept as it is, and a
	// text keeps its line ends: CR LF goes through the editor as LF and
	// back. NOTE: the field is a `form` of its own, so a page must not put
	// this inside one: a form inside a form hands its submit to the outer.
	import FilePlusIcon from '@lucide/svelte/icons/file-plus';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import UploadIcon from '@lucide/svelte/icons/upload';
	import type { HarnessFile, HarnessKind } from '#lib/api/types.js';
	import PromptField from '#lib/components/session/PromptField.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { fmtBytes } from '#lib/format.js';
	import { bytesOf, lineEnds, mainFile, textFile } from '#lib/harness.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { cn } from '#lib/utils.js';

	let {
		files = $bindable([]),
		kind,
		name,
		refused = null,
		onsave
	}: {
		files?: HarnessFile[];
		kind: HarnessKind;
		name: string;
		/** Why the last save was refused: said in the expanded field too. */
		refused?: string | null;
		/** `:w`, or Ctrl Enter in the field. */
		onsave?: () => void;
	} = $props();

	const main = $derived(mainFile(kind, name));
	let picked = $state('');
	const current = $derived(
		files.find((file) => file.path === picked) ??
			files.find((file) => file.path === main) ??
			files[0]
	);
	let adding = $state('');
	let renaming = $state<string | null>(null);
	let renamed = $state('');
	let renameInput = $state<HTMLInputElement | null>(null);
	let problem = $state('');
	let upload = $state<HTMLInputElement | null>(null);
	let field = $state<PromptField | null>(null);

	// A text that opens is written next: its keys are there without a click.
	// NOTE: not on a touch screen, where the focus raises the keyboard over it
	$effect(() => {
		if (field && !matchMedia('(pointer: coarse)').matches) field.focus();
	});

	const taken = (path: string) => files.some((file) => file.path === path);

	/** How the open text's lines end; the editor itself knows LF only. */
	const ends = $derived(current?.encoding === 'text' ? lineEnds(current.content) : 'lf');
	const shownText = $derived(
		!current ? '' : ends === 'crlf' ? current.content.replaceAll('\r\n', '\n') : current.content
	);

	function setContent(content: string) {
		if (!current || current.encoding !== 'text') return;
		const path = current.path;
		files = files.map((file) => (file.path === path ? { ...file, content } : file));
	}

	const setText = (text: string) =>
		setContent(ends === 'crlf' ? text.replaceAll('\n', '\r\n') : text);

	/** Every line end of the open text as LF: asked for, since it changes the file. */
	const plainEnds = () => setContent((current?.content ?? '').replace(/\r\n?/g, '\n'));

	$effect(() => {
		if (renaming !== null) renameInput?.focus();
	});

	/** Enter in a field of the list does that field's deed, not the page's form. */
	const onEnter = (deed: () => void) => (event: KeyboardEvent) => {
		if (event.key !== 'Enter') return;
		event.preventDefault();
		deed();
	};

	function add() {
		const path = adding.trim();
		problem = '';
		if (!path) return;
		if (taken(path)) return void (problem = `${path} is there already.`);
		files = [...files, textFile(path, '')];
		picked = path;
		adding = '';
	}

	function rename(from: string) {
		const to = renamed.trim();
		problem = '';
		if (!to || to === from) return void (renaming = null);
		if (taken(to)) return void (problem = `${to} is there already.`);
		files = files.map((file) => (file.path === from ? { ...file, path: to } : file));
		if (picked === from) picked = to;
		renaming = null;
	}

	function remove(path: string) {
		files = files.filter((file) => file.path !== path);
	}

	function toggleRun(path: string) {
		files = files.map((file) =>
			file.path === path ? { ...file, executable: !file.executable } : file
		);
	}

	/** A file of the device as one of the version's: text when it is UTF-8. */
	async function take(list: FileList | null) {
		problem = '';
		for (const picked of list ?? []) {
			const bytes = new Uint8Array(await picked.arrayBuffer());
			let file: HarnessFile;
			try {
				// NOTE: `ignoreBOM` keeps a byte order mark in the text: the file stays as it is
				const text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
				file = textFile(picked.name, text);
			} catch {
				let binary = '';
				for (const byte of bytes) binary += String.fromCharCode(byte);
				file = { path: picked.name, content: btoa(binary), encoding: 'base64', executable: false };
			}
			if (taken(file.path)) problem = `${file.path} is there already: rename or remove it first.`;
			else files = [...files, file];
		}
		if (upload) upload.value = '';
	}
</script>

<div class="flex min-w-0 flex-col gap-2">
	{#if kind === 'skill'}
		<ul
			class="flex flex-col divide-y rounded-md border text-sm"
			aria-label="Files"
			data-testid="harness-files"
		>
			{#each files as file (file.path)}
				<li
					class={cn(
						'flex flex-wrap items-center gap-2 px-2 py-1',
						file.path === current?.path && 'bg-muted'
					)}
				>
					{#if renaming === file.path}
						<div class="flex min-w-0 flex-1 items-center gap-1">
							<Input
								bind:value={renamed}
								bind:ref={renameInput}
								class="h-7 font-mono text-xs"
								aria-label="New path of {file.path}"
								onkeydown={(event: KeyboardEvent) => {
									if (event.key === 'Escape') renaming = null;
									else onEnter(() => rename(file.path))(event);
								}}
							/>
							<Button type="button" size="xs" onclick={() => rename(file.path)}>Rename</Button>
							<Button type="button" size="xs" variant="ghost" onclick={() => (renaming = null)}
								>Cancel</Button
							>
						</div>
					{:else}
						<button
							type="button"
							class="min-w-0 flex-1 truncate text-left font-mono text-xs hover:underline"
							aria-pressed={file.path === current?.path}
							onclick={() => (picked = file.path)}>{file.path}</button
						>
						<span class="text-xs text-muted-foreground tabular-nums">
							{file.encoding === 'base64' ? 'not text · ' : ''}{fmtBytes(bytesOf(file))}
						</span>
						<label
							class="inline-flex items-center gap-1 text-xs text-muted-foreground"
							title="Written with the bit that lets it run"
						>
							<input
								type="checkbox"
								checked={file.executable}
								onchange={() => toggleRun(file.path)}
								class="accent-primary"
								aria-label="{file.path} runs"
							/> runs
						</label>
						{#if file.path !== main}
							<Button
								type="button"
								size="xs"
								variant="ghost"
								aria-label="Rename {file.path}"
								onclick={() => {
									renaming = file.path;
									renamed = file.path;
								}}>Rename</Button
							>
							<Button
								type="button"
								size="icon-xs"
								variant="ghost"
								aria-label="Take {file.path} out"
								onclick={() => remove(file.path)}
							>
								<Trash2Icon class="size-3.5" aria-hidden="true" />
							</Button>
						{/if}
					{/if}
				</li>
			{/each}
			<li class="flex flex-wrap items-center gap-2 px-2 py-1">
				<div class="flex min-w-0 flex-1 items-center gap-1">
					<Input
						bind:value={adding}
						placeholder="scripts/check.sh"
						class="h-7 max-w-72 font-mono text-xs"
						aria-label="Path of a new file"
						data-testid="harness-file-path"
						onkeydown={onEnter(add)}
					/>
					<Button
						type="button"
						size="xs"
						variant="outline"
						disabled={!adding.trim()}
						data-testid="harness-file-add"
						onclick={add}
					>
						<FilePlusIcon class="size-3.5" aria-hidden="true" /> Add file
					</Button>
				</div>
				<input
					bind:this={upload}
					type="file"
					multiple
					class="hidden"
					onchange={(e) => take(e.currentTarget.files)}
				/>
				<Button type="button" size="xs" variant="ghost" onclick={() => upload?.click()}>
					<UploadIcon class="size-3.5" aria-hidden="true" /> From this device
				</Button>
			</li>
		</ul>
		{#if problem}
			<p class="text-xs text-critical" role="alert">{problem}</p>
		{/if}
	{/if}

	{#if !current}
		<p class="text-sm text-muted-foreground">No file.</p>
	{:else if current.encoding === 'base64'}
		<p class="rounded-md border p-3 text-sm text-muted-foreground">
			<span class="font-mono text-xs">{current.path}</span> is not text ({fmtBytes(
				bytesOf(current)
			)}): it is kept as it is.
		</p>
	{:else if ends === 'mixed'}
		<div
			class="flex flex-col items-start gap-2 rounded-md border p-3 text-sm text-muted-foreground"
			data-testid="harness-mixed-ends"
		>
			<p>
				<span class="font-mono text-xs">{current.path}</span> has line ends of more than one kind (CR
				LF on some lines, LF on others, or a CR alone). The editor knows one kind, so it is kept as it
				is until you say otherwise.
			</p>
			<Button type="button" size="xs" variant="outline" onclick={plainEnds}>
				Give every line an LF end and edit
			</Button>
		</div>
	{:else}
		{#key current.path}
			<div class="min-w-0" data-testid="harness-editor">
				<!-- NOTE: numbered always: the hub's warnings name lines -->
				<PromptField
					bind:this={field}
					plain
					mono
					problem={refused}
					links={current.path.endsWith('.md')}
					label="The text of {current.path}"
					placeholder={current.path.endsWith('.md') ? 'Markdown' : 'Text'}
					numbers={prefs.numbers === 'off' ? 'absolute' : prefs.numbers}
					highlight={prefs.editor.markdown && current.path.endsWith('.md')}
					rows={16}
					maxHeight={640}
					onsubmit={() => onsave?.()}
					{onsave}
					bind:text={() => shownText, setText}
				/>
			</div>
		{/key}
	{/if}
</div>
