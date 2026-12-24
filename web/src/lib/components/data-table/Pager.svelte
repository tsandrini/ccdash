<script lang="ts" module>
	/** The page sizes on offer. */
	export const PAGE_SIZES = [25, 50, 100, 250] as const;
</script>

<script lang="ts">
	// Where in a paged list one is and the way to its other pages: the foot
	// of a table, or of any other list the hub pages.
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import ChevronsLeftIcon from '@lucide/svelte/icons/chevrons-left';
	import ChevronsRightIcon from '@lucide/svelte/icons/chevrons-right';
	import { Button } from '#lib/components/ui/button/index.js';
	import { plural } from '#lib/format.js';

	let {
		page = $bindable(1),
		size = $bindable(PAGE_SIZES[0]),
		total,
		offset,
		noun = 'row',
		nouns,
		note
	}: {
		/** The page, from one. */
		page?: number;
		size?: number;
		/** Rows over every page. */
		total: number;
		/** Where the rows on show start, when they may be another page's still. */
		offset?: number;
		/** One row in words, and several where an `s` does not make it. */
		noun?: string;
		nouns?: string;
		/** Said after the count. */
		note?: string;
	} = $props();

	const pages = $derived(Math.max(1, Math.ceil(total / size)));
	const first = $derived(offset ?? (page - 1) * size);
</script>

<div
	class="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 text-xs text-muted-foreground"
	data-testid="table-footer"
>
	<span class="tabular-nums" data-testid="table-range">
		{first + 1}–{Math.min(first + size, total)} of {plural(total, noun, nouns)}{note
			? ` · ${note}`
			: ''}
	</span>
	{#if total > PAGE_SIZES[0]}
		<div class="flex items-center gap-1.5">
			<label class="hidden items-center gap-1.5 sm:flex">
				Per page
				<select
					class="h-7 rounded-md border border-input bg-background px-1 text-xs"
					value={size}
					onchange={(event) => {
						size = Number(event.currentTarget.value);
						page = 1;
					}}
					data-testid="table-size"
				>
					{#each PAGE_SIZES as option (option)}
						<option value={option}>{option}</option>
					{/each}
				</select>
			</label>
			<Button
				variant="outline"
				size="icon-xs"
				class="hidden sm:inline-flex"
				disabled={page <= 1}
				aria-label="First page"
				onclick={() => (page = 1)}
			>
				<ChevronsLeftIcon />
			</Button>
			<Button
				variant="outline"
				size="icon-xs"
				disabled={page <= 1}
				aria-label="Previous page"
				onclick={() => (page -= 1)}
				data-testid="table-previous"
			>
				<ChevronLeftIcon />
			</Button>
			<span class="tabular-nums" data-testid="table-page">Page {page} of {pages}</span>
			<Button
				variant="outline"
				size="icon-xs"
				disabled={page >= pages}
				aria-label="Next page"
				onclick={() => (page += 1)}
				data-testid="table-next"
			>
				<ChevronRightIcon />
			</Button>
			<Button
				variant="outline"
				size="icon-xs"
				class="hidden sm:inline-flex"
				disabled={page >= pages}
				aria-label="Last page"
				onclick={() => (page = pages)}
			>
				<ChevronsRightIcon />
			</Button>
		</div>
	{/if}
</div>
