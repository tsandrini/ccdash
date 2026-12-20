<script lang="ts" module>
	/** The page sizes on offer. */
	export const PAGE_SIZES = [25, 50, 100, 250] as const;

	type Order = { id: string; desc: boolean }[];
	/** The sorting as a text for a link: `-changed,name`. */
	export const encodeSort = (order: Order): string =>
		order.map((s) => (s.desc ? '-' : '') + s.id).join(',');
	export const decodeSort = (text: string): Order =>
		text
			.split(',')
			.filter(Boolean)
			.map((part) =>
				part.startsWith('-') ? { id: part.slice(1), desc: true } : { id: part, desc: false }
			);
</script>

<script lang="ts" generics="T">
	// The panel's table: rows already in memory, searched, sorted and paged
	// here. A toolbar (search, the page's filters, the column picker, the
	// page's actions), headers that sort (shift-click for a second key),
	// rows that can be ticked for what the page offers to do with several,
	// and a footer that says where in the list one is. Where its own width
	// is too small for columns and the page gave a `card`, the rows are
	// cards and the sorting moves into a menu. What it shows is state of the
	// page (bound), so the page can keep it in its address.
	import {
		getCoreRowModel,
		getPaginationRowModel,
		getSortedRowModel,
		type ColumnDef,
		type RowSelectionState,
		type SortingState,
		type Updater,
		type VisibilityState
	} from '@tanstack/table-core';
	import ArrowDownIcon from '@lucide/svelte/icons/arrow-down';
	import ArrowDownUpIcon from '@lucide/svelte/icons/arrow-down-up';
	import ArrowUpIcon from '@lucide/svelte/icons/arrow-up';
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import ChevronsLeftIcon from '@lucide/svelte/icons/chevrons-left';
	import ChevronsRightIcon from '@lucide/svelte/icons/chevrons-right';
	import ChevronsUpDownIcon from '@lucide/svelte/icons/chevrons-up-down';
	import ColumnsIcon from '@lucide/svelte/icons/columns-3';
	import XIcon from '@lucide/svelte/icons/x';
	import { untrack, type Snippet } from 'svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import {
		FlexRender,
		createSvelteTable,
		renderSnippet
	} from '#lib/components/ui/data-table/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import * as Table from '#lib/components/ui/table/index.js';
	import { plural } from '#lib/format.js';
	import { folded, hasWords, searchWords } from '#lib/match.js';
	import { cn } from '#lib/utils.js';
	import SearchBox from './SearchBox.svelte';

	let {
		columns,
		rows,
		rowId,
		text,
		search = $bindable(''),
		sort = $bindable(''),
		page = $bindable(1),
		size = $bindable(PAGE_SIZES[0]),
		hidden = $bindable([]),
		selected = $bindable([]),
		width = $bindable(0),
		loading = false,
		selectable = false,
		label,
		noun = 'row',
		nouns,
		emptyText,
		searchHint = 'Search',
		rowClass,
		filters,
		actions,
		bulk,
		card,
		cardBelow = 640
	}: {
		columns: ColumnDef<T>[];
		/** The rows after the page's own filters. */
		rows: T[];
		rowId: (row: T) => string;
		/** What search looks through for a row; no search box without it. */
		text?: (row: T) => string;
		search?: string;
		/** The sorting as `encodeSort` writes it. */
		sort?: string;
		/** The page, from one. */
		page?: number;
		size?: number;
		/** The ids of the columns not shown. */
		hidden?: string[];
		/** The ids of the ticked rows. */
		selected?: string[];
		/** Out only: the table's own width in pixels, for a page that sheds
		 * columns by it. */
		width?: number;
		/** The first load is still on its way. */
		loading?: boolean;
		selectable?: boolean;
		/** What the table lists, for assistive technology. */
		label: string;
		/** One row in words ("worktree"), for the counts. */
		noun?: string;
		/** Several of them, where an `s` does not make it ("entries"). */
		nouns?: string;
		/** What an empty table says when nothing was searched for. */
		emptyText?: string;
		/** The search box's placeholder. */
		searchHint?: string;
		rowClass?: (row: T) => string | false | null | undefined;
		/** The page's filters, after the search box. */
		filters?: Snippet;
		/** The page's own buttons, at the right end of the toolbar. */
		actions?: Snippet;
		/** What can be done with the ticked rows. */
		bulk?: Snippet<[T[]]>;
		/** A row as a card, for a width too small for the columns. */
		card?: Snippet<[T]>;
		/** Below this many pixels of its own width the rows are cards. */
		cardBelow?: number;
	} = $props();

	const words = $derived(searchWords(search));
	const texts = $derived(text ? rows.map((row) => folded(text(row))) : []);
	const found = $derived(
		text && words.length ? rows.filter((_, index) => hasWords(texts[index], words)) : rows
	);
	const sorting = $derived<SortingState>(decodeSort(sort));
	const visibility = $derived<VisibilityState>(Object.fromEntries(hidden.map((id) => [id, false])));
	const selection = $derived<RowSelectionState>(
		Object.fromEntries(selected.map((id) => [id, true]))
	);
	const pages = $derived(Math.max(1, Math.ceil(found.length / size)));
	const ticked = $derived(rows.filter((row) => selection[rowId(row)]));
	const cards = $derived(Boolean(card) && width > 0 && width < cardBelow);

	const apply = <S,>(updater: Updater<S>, current: S): S =>
		typeof updater === 'function' ? (updater as (old: S) => S)(current) : updater;

	/** The column of tick boxes. */
	const tick: ColumnDef<T> = {
		id: '_tick',
		enableSorting: false,
		enableHiding: false,
		header: () => renderSnippet(tickAll),
		cell: ({ row }) => renderSnippet(tickOne, { id: row.id }),
		meta: { headClass: 'w-9', cellClass: 'w-9' }
	};

	const table = createSvelteTable<T>({
		get data() {
			return found;
		},
		get columns() {
			return selectable ? [tick, ...columns] : columns;
		},
		state: {
			get sorting() {
				return sorting;
			},
			get pagination() {
				return { pageIndex: page - 1, pageSize: size };
			},
			get columnVisibility() {
				return visibility;
			},
			get rowSelection() {
				return selection;
			}
		},
		getRowId: (row) => rowId(row),
		enableSortingRemoval: true,
		// NOTE: the page is the page's state: nothing here rewinds it behind its back
		autoResetPageIndex: false,
		onSortingChange: (updater) => {
			sort = encodeSort(apply(updater, sorting));
			page = 1;
		},
		onPaginationChange: (updater) => {
			const next = apply(updater, { pageIndex: page - 1, pageSize: size });
			[page, size] = [next.pageIndex + 1, next.pageSize];
		},
		onColumnVisibilityChange: (updater) => {
			const next = apply(updater, visibility);
			hidden = Object.keys(next).filter((id) => next[id] === false);
		},
		onRowSelectionChange: (updater) => {
			const next = apply(updater, selection);
			selected = Object.keys(next).filter((id) => next[id]);
		},
		getCoreRowModel: getCoreRowModel(),
		getSortedRowModel: getSortedRowModel(),
		getPaginationRowModel: getPaginationRowModel()
	});

	const sortable = $derived(table.getAllLeafColumns().filter((column) => column.getCanSort()));
	const nameOf = (column: (typeof sortable)[number]) => column.columnDef.meta?.label ?? column.id;

	// never a page past the last one, never a tick on a row that is gone
	$effect(() => {
		if (!loading && page > pages) page = pages;
	});
	$effect(() => {
		const ids = rows.map(rowId);
		untrack(() => {
			if (selected.some((id) => !ids.includes(id)))
				selected = selected.filter((id) => ids.includes(id));
		});
	});
</script>

{#snippet tickAll()}
	<Checkbox
		checked={table.getIsAllRowsSelected()}
		indeterminate={table.getIsSomeRowsSelected()}
		onCheckedChange={(on) => table.toggleAllRowsSelected(on)}
		aria-label="Pick every {noun} found"
		data-testid="tick-all"
	/>
{/snippet}

{#snippet tickOne({ id }: { id: string })}
	<Checkbox
		checked={selection[id] ?? false}
		onCheckedChange={(on) => table.getRow(id).toggleSelected(on)}
		aria-label="Pick this {noun}"
		data-testid="tick"
	/>
{/snippet}

<div
	class="flex min-w-0 flex-col gap-2"
	bind:clientWidth={width}
	data-testid="data-table"
	data-rows={found.length}
	data-page={page}
	data-layout={cards ? 'cards' : 'table'}
>
	<div class="flex flex-wrap items-center gap-2">
		{#if text}
			<SearchBox bind:value={search} hint={searchHint} onchange={() => (page = 1)} />
		{/if}
		{@render filters?.()}
		<div class="ms-auto flex items-center gap-2">
			{@render actions?.()}
			{#if cards}
				{#if sortable.length}
					<DropdownMenu.Root>
						<DropdownMenu.Trigger>
							{#snippet child({ props })}
								<Button {...props} variant="outline" size="sm" class="h-8" data-testid="table-sort">
									<ArrowDownUpIcon />
									<span class="hidden sm:inline">Sort</span>
								</Button>
							{/snippet}
						</DropdownMenu.Trigger>
						<DropdownMenu.Content align="end" class="min-w-44">
							{#each sortable as column (column.id)}
								{@const order = column.getIsSorted()}
								<DropdownMenu.Item
									closeOnSelect={false}
									onSelect={() => column.toggleSorting(undefined, false)}
								>
									<span class="flex-1">{nameOf(column)}</span>
									{#if order === 'asc'}<ArrowUpIcon class="size-3.5" />
									{:else if order === 'desc'}<ArrowDownIcon class="size-3.5" />{/if}
								</DropdownMenu.Item>
							{/each}
						</DropdownMenu.Content>
					</DropdownMenu.Root>
				{/if}
			{:else}
				<DropdownMenu.Root>
					<DropdownMenu.Trigger>
						{#snippet child({ props })}
							<Button
								{...props}
								variant="outline"
								size="sm"
								class="h-8"
								data-testid="table-columns"
							>
								<ColumnsIcon />
								<span class="hidden sm:inline">Columns</span>
							</Button>
						{/snippet}
					</DropdownMenu.Trigger>
					<DropdownMenu.Content align="end" class="max-h-96 min-w-52 overflow-y-auto">
						{#each table
							.getAllLeafColumns()
							.filter((column) => column.getCanHide()) as column (column.id)}
							<DropdownMenu.CheckboxItem
								checked={column.getIsVisible()}
								onCheckedChange={(on) => column.toggleVisibility(on)}
								closeOnSelect={false}
								data-column={column.id}
							>
								{column.columnDef.meta?.label ?? column.id}
							</DropdownMenu.CheckboxItem>
						{/each}
					</DropdownMenu.Content>
				</DropdownMenu.Root>
			{/if}
		</div>
	</div>

	{#if bulk && ticked.length}
		<div
			class="flex flex-wrap items-center gap-2 rounded-md border border-primary/30 bg-primary/5 px-2.5 py-1.5 text-sm"
			data-testid="table-bulk"
		>
			<span class="font-medium tabular-nums">{ticked.length} picked</span>
			{@render bulk(ticked)}
			<Button
				variant="ghost"
				size="xs"
				class="ms-auto"
				onclick={() => (selected = [])}
				data-testid="table-untick"
			>
				<XIcon />
				Clear
			</Button>
		</div>
	{/if}

	{#if cards && card}
		{#if loading}
			<div class="flex flex-col gap-2">
				{#each [0, 1, 2] as line (line)}<Skeleton class="h-20 w-full" />{/each}
			</div>
		{:else}
			{#if selectable && found.length}
				<label class="flex items-center gap-2 px-1 text-xs text-muted-foreground">
					{@render tickAll()}
					Pick every {noun} found
				</label>
			{/if}
			<ul class="flex flex-col gap-2" aria-label={label}>
				{#each table.getRowModel().rows as row (row.id)}
					<li
						class={cn(
							'flex min-w-0 gap-2 rounded-lg border bg-card p-3 text-sm',
							selection[row.id] && 'border-primary/50',
							rowClass?.(row.original)
						)}
						data-row={row.id}
					>
						{#if selectable}
							<span class="pt-0.5">{@render tickOne({ id: row.id })}</span>
						{/if}
						<div class="min-w-0 flex-1">{@render card(row.original)}</div>
					</li>
				{:else}
					<li
						class="rounded-lg border p-6 text-center text-sm text-muted-foreground"
						data-testid="table-empty"
					>
						{words.length ? 'Nothing matches the search.' : (emptyText ?? `No ${noun} here.`)}
					</li>
				{/each}
			</ul>
		{/if}
	{:else}
		<div class="overflow-x-auto rounded-md border">
			<Table.Root aria-label={label}>
				<Table.Header class="bg-muted/50">
					{#each table.getHeaderGroups() as group (group.id)}
						<Table.Row class="hover:bg-transparent">
							{#each group.headers as header (header.id)}
								{@const column = header.column}
								{@const order = column.getIsSorted()}
								<Table.Head
									class={cn(
										'h-8 text-xs whitespace-nowrap text-muted-foreground',
										column.columnDef.meta?.headClass
									)}
									aria-sort={order === 'asc'
										? 'ascending'
										: order === 'desc'
											? 'descending'
											: undefined}
									title={column.columnDef.meta?.title}
								>
									{#if header.isPlaceholder}
										<!-- nothing -->
									{:else if column.getCanSort()}
										<button
											type="button"
											class={cn(
												'-mx-1.5 inline-flex h-6 items-center gap-1 rounded px-1.5 font-medium text-inherit outline-none hover:bg-muted hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50',
												order && 'text-foreground'
											)}
											onclick={(event) => column.toggleSorting(undefined, event.shiftKey)}
											data-sort={column.id}
											data-order={order || 'none'}
										>
											<FlexRender content={column.columnDef.header} context={header.getContext()} />
											{#if order === 'asc'}<ArrowUpIcon class="size-3" />
											{:else if order === 'desc'}<ArrowDownIcon class="size-3" />
											{:else}<ChevronsUpDownIcon class="size-3 opacity-40" />{/if}
											{#if order && sorting.length > 1}
												<span class="text-[0.65rem] tabular-nums">{column.getSortIndex() + 1}</span>
											{/if}
										</button>
									{:else}
										<FlexRender content={column.columnDef.header} context={header.getContext()} />
									{/if}
								</Table.Head>
							{/each}
						</Table.Row>
					{/each}
				</Table.Header>
				<Table.Body>
					{#if loading}
						{#each [0, 1, 2, 3, 4] as line (line)}
							<Table.Row class="hover:bg-transparent">
								{#each table.getVisibleLeafColumns() as column (column.id)}
									<Table.Cell><Skeleton class="h-4 w-full max-w-32" /></Table.Cell>
								{/each}
							</Table.Row>
						{/each}
					{:else}
						{#each table.getRowModel().rows as row (row.id)}
							<Table.Row
								class={cn('align-top', rowClass?.(row.original))}
								data-state={selection[row.id] ? 'selected' : undefined}
								data-row={row.id}
							>
								{#each row.getVisibleCells() as cell (cell.id)}
									<Table.Cell class={cn('py-1.5', cell.column.columnDef.meta?.cellClass)}>
										<FlexRender content={cell.column.columnDef.cell} context={cell.getContext()} />
									</Table.Cell>
								{/each}
							</Table.Row>
						{:else}
							<Table.Row class="hover:bg-transparent">
								<Table.Cell
									colspan={table.getVisibleLeafColumns().length}
									class="h-20 text-center text-muted-foreground"
									data-testid="table-empty"
								>
									{words.length ? 'Nothing matches the search.' : (emptyText ?? `No ${noun} here.`)}
								</Table.Cell>
							</Table.Row>
						{/each}
					{/if}
				</Table.Body>
			</Table.Root>
		</div>
	{/if}

	{#if !loading && found.length}
		<div
			class="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 text-xs text-muted-foreground"
			data-testid="table-footer"
		>
			<span class="tabular-nums" data-testid="table-range">
				{(page - 1) * size + 1}–{Math.min(page * size, found.length)} of {plural(
					found.length,
					noun,
					nouns
				)}{#if found.length !== rows.length}{` · ${rows.length - found.length} hidden by the search`}{/if}
			</span>
			{#if found.length > PAGE_SIZES[0]}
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
	{/if}
</div>
