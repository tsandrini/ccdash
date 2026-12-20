<script lang="ts">
	// What differs between the files of two versions: a line per file with
	// its size of change, and the diff of each changed file as `git diff`
	// would print it. Characters a reader does not see are written out in
	// the diff (`⟨U+200B⟩`) and counted for the file: whoever publishes
	// reads what is there. A file that stays as it was is only named.
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import type { HarnessFile } from '#lib/api/types.js';
	import CodeBlock from '#lib/components/session/CodeBlock.svelte';
	import { plural } from '#lib/format.js';
	import { versionDiff, type FileDiff } from '#lib/linediff.js';
	import { cn } from '#lib/utils.js';

	let {
		before,
		after,
		from
	}: {
		/** The files to compare with; none for a first version. */
		before: HarnessFile[];
		after: HarnessFile[];
		/** What `before` is, in words ("version 3", "nothing"). */
		from: string;
	} = $props();

	const diff = $derived(versionDiff(before, after));
	const changed = $derived(diff.filter((file) => file.status !== 'same'));
	const same = $derived(diff.filter((file) => file.status === 'same'));
	const totals = $derived({
		added: changed.reduce((sum, file) => sum + file.added, 0),
		removed: changed.reduce((sum, file) => sum + file.removed, 0),
		hidden: changed.reduce((sum, file) => sum + file.hidden, 0)
	});
	/** Files the reader closed, by path: a changed file is open until then. */
	let closed = $state<Record<string, boolean>>({});

	const STATUS: Record<FileDiff['status'], string> = {
		added: 'new',
		removed: 'removed',
		changed: 'changed',
		same: 'the same'
	};
</script>

<section class="flex flex-col gap-1" data-testid="harness-diff">
	<p class="flex flex-wrap items-baseline gap-x-2 text-xs text-muted-foreground">
		{#if changed.length}
			<span>
				{plural(changed.length, 'file')} changed against {from}
			</span>
			<span class="tabular-nums">
				<span class="text-[var(--working)]">+{totals.added}</span>
				<span class="text-destructive">−{totals.removed}</span>
			</span>
		{:else}
			<span>Nothing differs from {from}.</span>
		{/if}
		{#if same.length}
			<span title={same.map((file) => file.path).join('\n')}
				>· {plural(same.length, 'file')} as {same.length === 1 ? 'it was' : 'they were'}</span
			>
		{/if}
	</p>
	{#if totals.hidden}
		<p class="text-xs text-muted-foreground" data-testid="harness-diff-hidden">
			{plural(totals.hidden, 'character')} of the new lines {totals.hidden === 1 ? 'draws' : 'draw'}
			nothing on a screen or {totals.hidden === 1 ? 'passes' : 'pass'} for a space: written out below
			as <code>⟨U+…⟩</code>.
		</p>
	{/if}
	<ul class="flex flex-col">
		{#each changed as file (file.path)}
			{@const open = !closed[file.path]}
			<li>
				<button
					type="button"
					class="flex w-full items-center gap-1.5 rounded px-1 py-1 text-left text-sm hover:bg-muted"
					aria-expanded={open}
					onclick={() => (closed[file.path] = open)}
				>
					<ChevronRightIcon
						class={cn('size-3.5 shrink-0 transition-transform', open && 'rotate-90')}
						aria-hidden="true"
					/>
					<span class="min-w-0 truncate font-mono text-xs">{file.path}</span>
					<span class="text-xs text-muted-foreground">{STATUS[file.status]}</span>
					<span class="ml-auto text-xs whitespace-nowrap tabular-nums">
						{#if file.binary}
							<span class="text-muted-foreground">not text</span>
						{:else}
							<span class="text-[var(--working)]">+{file.added}</span>
							<span class="text-destructive">−{file.removed}</span>
						{/if}
					</span>
				</button>
				{#if open}
					{#if file.coarse}
						<p
							class="mb-1 rounded-md border border-warning/60 bg-warning/10 p-2 text-xs"
							role="alert"
							data-testid="harness-diff-coarse"
						>
							More lines of this file changed than are compared one by one: between the first and
							the last change, the old text is shown as removed and the new one as added, the lines
							that stayed among them too.
						</p>
					{/if}
					<CodeBlock code={file.text} lang="diff" class="mt-0 mb-2" bodyClass="max-h-[70vh]" />
				{/if}
			</li>
		{/each}
	</ul>
</section>
