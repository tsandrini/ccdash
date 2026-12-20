<script lang="ts">
	// A new instruction or skill: what it is, where it applies and its
	// name first, then its text in the editor. Saving makes the entry with
	// a first draft; nothing reaches Claude before that draft is published.
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import { beforeNavigate, goto } from '$app/navigation';
	import { access } from '#lib/access.svelte.js';
	import type { HarnessFile, HarnessKind, HarnessScope } from '#lib/api/types.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { createHarnessEntry } from '#lib/api/index.js';
	import FilesEditor from '#lib/components/harness/FilesEditor.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import {
		EVERYWHERE,
		KIND_HINT,
		KIND_LABEL,
		mainFile,
		placeOf,
		refusalText,
		sameFiles,
		starter,
		validName
	} from '#lib/harness.js';
	import { live } from '#lib/live/store.svelte.js';
	import { cn } from '#lib/utils.js';

	let kind = $state<HarnessKind>('instruction');
	/** A workspace's name, or `EVERYWHERE`. */
	let at = $state(access.limited ? '' : EVERYWHERE);
	let name = $state('');
	let paths = $state('');
	let note = $state('');
	/** The fields first, then the text; back to the fields keeps the text. */
	let step = $state<'fields' | 'text'>('fields');
	/** The text, once the fields were set a first time. */
	let files = $state<HarnessFile[] | null>(null);
	/** What `files` started as: the text is the writer's own once it differs. */
	let started = $state<HarnessFile[]>([]);
	/** The kind `files` was started for. */
	let startedAs = $state<HarnessKind>('instruction');
	let error = $state('');
	let busy = $state(false);
	let made = false;

	const A: Record<HarnessKind, string> = { instruction: 'an instruction', skill: 'a skill' };
	const scope = $derived<HarnessScope | null>(
		at === EVERYWHERE ? { at: 'everywhere' } : at ? { at: 'workspace', workspace: at } : null
	);
	const nameOk = $derived(validName(name));
	const ready = $derived(nameOk && scope !== null);
	const dirty = $derived(files !== null && !sameFiles(files, started));

	function write() {
		if (!ready) return;
		const kept =
			files !== null &&
			dirty &&
			(kind === startedAs ||
				!confirm(`What you wrote is the text of ${A[startedAs]}. Drop it and start ${A[kind]}?`));
		if (kept && kind !== startedAs) {
			kind = startedAs;
			return;
		}
		if (kept && files) {
			// NOTE: the text is kept; an instruction's one file follows the name
			if (kind === 'instruction' && files.length === 1) {
				files = [{ ...files[0], path: mainFile(kind, name) }];
			}
		} else {
			const fresh = starter(kind, name, kind === 'instruction' ? paths : '');
			files = fresh;
			started = fresh;
			startedAs = kind;
		}
		error = '';
		step = 'text';
	}

	$effect(() => {
		// NOTE: a key held to workspaces makes nothing for everywhere; known once the hub has said
		if (access.limited && at === EVERYWHERE) at = '';
	});

	async function create() {
		// NOTE: also reached by Ctrl Enter and `:w`, which no button's state holds back
		if (!files || !scope || busy || !access.can('harness:write')) return;
		busy = true;
		error = '';
		try {
			const written = await createHarnessEntry({ kind, scope, name, files, note });
			made = true;
			await goto(`/harness/${written.entry.id}?tab=drafts`);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = refusalText(e);
		} finally {
			busy = false;
		}
	}

	beforeNavigate((navigation) => {
		if (made || !dirty) return;
		if (!confirm('What you wrote is not saved. Leave it?')) navigation.cancel();
	});
</script>

<svelte:head>
	<title>New · Harness · ccdash</title>
</svelte:head>

<div class="mx-auto flex max-w-3xl min-w-0 flex-col gap-4 p-3 sm:p-4">
	<a
		href="/harness"
		class="inline-flex w-fit items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
	>
		<ArrowLeftIcon class="size-3.5" aria-hidden="true" /> Harness
	</a>
	<h1 class="text-lg font-semibold">New instruction or skill</h1>

	<form
		class="flex flex-col gap-3"
		onsubmit={(e) => {
			e.preventDefault();
			write();
		}}
	>
		<fieldset class="grid gap-2 sm:grid-cols-2" disabled={step === 'text'}>
			<legend class="sr-only">Kind</legend>
			{#each ['instruction', 'skill'] as const as k (k)}
				<label
					data-testid="harness-new-kind"
					data-kind={k}
					class={cn(
						'flex cursor-pointer flex-col gap-0.5 rounded-lg border p-2 text-sm',
						kind === k && 'border-primary bg-muted',
						step === 'text' && 'cursor-default opacity-70'
					)}
				>
					<span class="flex items-center gap-2 font-medium">
						<input type="radio" bind:group={kind} value={k} class="accent-primary" />
						{KIND_LABEL[k]}
					</span>
					<span class="text-xs text-muted-foreground">{KIND_HINT[k]}</span>
				</label>
			{/each}
		</fieldset>

		<div class="grid gap-3 sm:grid-cols-2">
			<label class="flex flex-col gap-1 text-xs text-muted-foreground">
				Applies
				<select
					class="h-8 rounded-lg border border-input bg-transparent px-2 text-sm text-foreground dark:bg-input/30"
					data-testid="harness-new-applies"
					bind:value={at}
					disabled={step === 'text'}
				>
					{#if !access.limited}
						<option value={EVERYWHERE}>Everywhere: every machine, every workspace</option>
					{:else}
						<option value="" disabled>pick a workspace</option>
					{/if}
					{#each live.workspaces as w (w)}<option value={w}>Workspace {w}</option>{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1 text-xs text-muted-foreground">
				Name
				<Input
					bind:value={name}
					placeholder={kind === 'skill' ? 'release-checklist' : 'commit-messages'}
					class="font-mono text-foreground"
					disabled={step === 'text'}
					aria-invalid={name !== '' && !nameOk}
					data-testid="harness-new-name"
				/>
			</label>
			{#if kind === 'instruction'}
				<label class="flex flex-col gap-1 text-xs text-muted-foreground sm:col-span-2">
					Only when Claude touches these files (globs, a comma between; empty: always)
					<Input
						bind:value={paths}
						placeholder="src/api/**, *.proto"
						class="font-mono text-foreground"
						disabled={step === 'text' || (files !== null && dirty)}
						data-testid="harness-new-paths"
					/>
					{#if files !== null && dirty && step === 'fields'}
						<span data-testid="harness-new-paths-kept">
							The text is yours now: this field no longer writes into it. Change <code>paths:</code> in
							its frontmatter.
						</span>
					{/if}
				</label>
			{/if}
		</div>
		{#if name && !nameOk}
			<p class="text-xs text-critical" role="alert" data-testid="harness-new-refused">
				A name is lower-case letters, digits, <code>.</code>, <code>_</code> and <code>-</code>, a
				letter or a digit first, at most 64 characters.
			</p>
		{/if}
		{#if scope && nameOk}
			<p class="text-xs text-muted-foreground" data-testid="harness-new-place">
				Its place on a machine is
				<span class="font-mono">{placeOf({ kind, scope, name })}</span>{kind === 'skill'
					? `, where /${name} runs it.`
					: '.'}
			</p>
		{/if}
		<div class="flex items-center gap-2">
			{#if step === 'fields'}
				<Button
					type="submit"
					size="sm"
					disabled={!ready}
					needs="harness:write"
					data-testid="harness-new-write"
				>
					{files && dirty ? 'Back to its text' : 'Write its text'}
				</Button>
			{:else}
				<Button type="button" size="sm" variant="outline" onclick={() => (step = 'fields')}>
					Change the fields above
				</Button>
			{/if}
		</div>
	</form>

	{#if files !== null && step === 'text'}
		<form
			class="flex min-w-0 flex-col gap-3"
			onsubmit={(e) => {
				e.preventDefault();
				void create();
			}}
		>
			<FilesEditor bind:files {kind} {name} onsave={create} />
			<label class="flex flex-col gap-1 text-xs text-muted-foreground">
				What it is for, in a line
				<Input
					bind:value={note}
					maxlength={200}
					placeholder="say why, for whoever publishes it"
					class="text-foreground"
				/>
			</label>
			{#if error}
				<p class="rounded-md border border-critical/50 p-2 text-sm text-critical" role="alert">
					{error}
				</p>
			{/if}
			<div class="flex flex-wrap items-center gap-2">
				<Button type="submit" size="sm" disabled={busy} needs="harness:write"
					>Save as a draft</Button
				>
				<Button href="/harness" size="sm" variant="ghost">Cancel</Button>
				<span class="ml-auto text-xs text-muted-foreground">
					Saving makes a draft; publishing it is a step of its own.
				</span>
			</div>
		</form>
	{/if}
</div>
