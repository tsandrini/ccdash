<script lang="ts" generics="Row extends CheckRow">
	// "On your machines" of a form that makes something on several of them:
	// what each has there, whether it gets it, and how its files get there.
	// What is asked about a row, and what else it offers, is the form's.
	import type { Snippet } from 'svelte';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import { filesText, type FilesOn } from '#lib/machine-files.js';
	import type { CheckRow } from './rows.js';

	let {
		what,
		machines,
		rows,
		stale = false,
		testid,
		ontick,
		aside,
		question,
		below,
		foot
	}: {
		/** What is made: "workspace", "project". */
		what: string;
		/** The machines as the hub's check has them. */
		machines: FilesOn[];
		rows: Row[];
		/** The rows are of what was typed before. */
		stale?: boolean;
		testid: string;
		ontick: (row: Row, on: boolean) => void;
		/** What a row offers at its end. */
		aside?: Snippet<[Row]>;
		/** What a row that waits for the owner's word asks. */
		question?: Snippet<[Row]>;
		below?: Snippet<[Row]>;
		foot?: Snippet;
	} = $props();

	const files = $derived(filesText(machines, what));
</script>

<section class="flex flex-col gap-1.5">
	<h3 class="text-sm">On your machines</h3>
	{#if files}<p class="text-xs text-muted-foreground" data-testid="{testid}-files">{files}</p>{/if}
	{#if rows.length}
		<ul
			class="divide-y rounded-lg border bg-card text-sm transition-opacity {stale
				? 'opacity-60'
				: ''}"
			data-testid={testid}
		>
			{#each rows as row (row.host)}
				<li
					class="flex flex-col gap-2 px-3 py-2 first:rounded-t-lg last:rounded-b-lg {row.asks
						? 'bg-warning/10'
						: ''}"
					data-testid="new-on-{row.host}"
				>
					<div class="flex items-start gap-2.5">
						<Checkbox
							class="mt-0.5"
							checked={row.on}
							indeterminate={row.asks}
							disabled={row.fixed || row.asks}
							onCheckedChange={(on) => ontick(row, on === true)}
							aria-label="{row.host} has it"
						/>
						<div class="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-2 gap-y-1">
							<span class="font-medium">{row.host}</span>
							{#if row.files}
								<span
									class="rounded-full border px-1.5 text-[11px] leading-4 text-muted-foreground {row
										.files.synced
										? ''
										: 'border-dashed'}"
									title={row.files.synced
										? 'The workspace sync carries its files between the machines'
										: `Its files do not travel: ${row.files.why}`}>{row.files.text}</span
								>
							{/if}
							<span class="min-w-0 {row.asks ? '' : 'text-muted-foreground'}">{row.text}</span>
							{#if row.path}
								<span
									class="w-full truncate font-mono text-xs text-muted-foreground"
									title={row.path}>{row.path}</span
								>
							{/if}
						</div>
						{@render aside?.(row)}
					</div>
					{#if row.asks && question}
						<div class="flex flex-wrap items-center gap-2 pl-6.5">{@render question(row)}</div>
					{/if}
					{@render below?.(row)}
				</li>
			{/each}
		</ul>
		{@render foot?.()}
	{:else}
		<p class="text-xs text-muted-foreground">Asking the machines…</p>
	{/if}
</section>
