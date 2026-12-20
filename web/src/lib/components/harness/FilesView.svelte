<script lang="ts">
	// The files of one version, to read: an instruction's one text, or a
	// skill's files with one of them open. A file that is not text is named
	// with its size.
	import type { HarnessFile } from '#lib/api/types.js';
	import CodeBlock from '#lib/components/session/CodeBlock.svelte';
	import { fmtBytes } from '#lib/format.js';
	import { bytesOf, langOf } from '#lib/harness.js';
	import { cn } from '#lib/utils.js';

	let {
		files,
		main,
		picked = $bindable('')
	}: {
		files: HarnessFile[];
		/** The file open at first: the kind's own text. */
		main: string;
		/** The path of the file that is open. */
		picked?: string;
	} = $props();

	const shown = $derived(
		files.find((file) => file.path === picked) ??
			files.find((file) => file.path === main) ??
			files[0]
	);
</script>

<div class="flex min-w-0 flex-col gap-2">
	{#if files.length > 1}
		<ul class="flex flex-wrap gap-1" aria-label="Files">
			{#each files as file (file.path)}
				<li>
					<button
						type="button"
						class={cn(
							'rounded-md border px-2 py-0.5 font-mono text-xs hover:bg-muted',
							file.path === shown?.path && 'border-primary bg-muted'
						)}
						aria-pressed={file.path === shown?.path}
						onclick={() => (picked = file.path)}
					>
						{file.path}{#if file.executable}<span
								class="ml-1 text-muted-foreground"
								title="Written with the bit that lets it run">*</span
							>{/if}
					</button>
				</li>
			{/each}
		</ul>
	{/if}
	{#if !shown}
		<p class="text-sm text-muted-foreground">This version has no file.</p>
	{:else if shown.encoding === 'base64'}
		<p class="rounded-md border p-3 text-sm text-muted-foreground">
			<span class="font-mono text-xs">{shown.path}</span> is not text ({fmtBytes(bytesOf(shown))}).
		</p>
	{:else}
		<CodeBlock
			code={shown.content}
			lang={langOf(shown.path)}
			class="mt-0"
			bodyClass="max-h-[75vh]"
		/>
	{/if}
</div>
