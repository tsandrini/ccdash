<script lang="ts" generics="T extends Record<string, unknown>">
	// A table whose column headers sort it; text columns sort by name,
	// ascending first. Where room is short the headers and the texts wrap and
	// the first column is cut; a figure stays whole, and one of two
	// (`5380 (129 failed)`, `+431 −0`) breaks between them only.
	import type { SortColumn } from '#lib/charts.js';

	let { columns, rows, sortKey }: { columns: SortColumn<T>[]; rows: T[]; sortKey: string } =
		$props();

	// the initial sort only; the reader changes it from there
	// svelte-ignore state_referenced_locally
	let key = $state(sortKey);
	let desc = $state(true);

	const column = $derived(columns.find((c) => c.key === key) ?? columns[0]);
	const sorted = $derived(
		[...rows].sort((a, b) => {
			const c = column.text
				? String(a[key] ?? '').localeCompare(String(b[key] ?? ''))
				: (Number(a[key] ?? -Infinity) || -Infinity) - (Number(b[key] ?? -Infinity) || -Infinity);
			return desc ? -c : c;
		})
	);

	function sortBy(c: SortColumn<T>) {
		if (key === c.key) desc = !desc;
		else {
			key = c.key;
			desc = !c.text;
		}
	}

	const text = (c: SortColumn<T>, row: T) =>
		c.fmt ? c.fmt(row[c.key], row) : String(row[c.key] ?? '');
	const figures = (text: string) => text.split(/ (?=[(−])/);
</script>

<div class="overflow-x-auto">
	<table class="w-full border-collapse text-xs tabular-nums">
		<thead>
			<tr>
				{#each columns as c (c.key)}
					<th
						scope="col"
						class="border-b px-1.5 py-1.5 align-bottom font-medium wrap-normal text-muted-foreground {c.text
							? 'text-left'
							: 'text-right'}"
						aria-sort={c.key === key ? (desc ? 'descending' : 'ascending') : 'none'}
					>
						<button
							type="button"
							class="[text-align:inherit] hover:text-foreground"
							onclick={() => sortBy(c)}
							>{c.label}{c.key === key ? (desc ? '\u00a0↓' : '\u00a0↑') : ''}</button
						>
					</th>
				{/each}
			</tr>
		</thead>
		<tbody>
			{#each sorted as row, i (i)}
				<tr>
					{#each columns as c, j (c.key)}
						{#if j === 0}
							<th
								scope="row"
								class="sticky left-0 max-w-[28ch] min-w-[14ch] border-b bg-card px-1.5 py-1.5 text-left font-medium"
								title={text(c, row)}><span class="line-clamp-1 break-all">{text(c, row)}</span></th
							>
						{:else}
							<td class="border-b px-1.5 py-1.5 {c.text ? 'min-w-[14ch] text-left' : 'text-right'}">
								{#if c.text}{text(c, row)}{:else}
									{#each figures(text(c, row)) as figure, k (k)}
										{k ? ' ' : ''}<span class="whitespace-nowrap">{figure}</span>
									{/each}
								{/if}
							</td>
						{/if}
					{/each}
				</tr>
			{/each}
		</tbody>
	</table>
</div>
