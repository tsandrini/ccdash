<script lang="ts" module>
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
	// The panel's table. Without `total` its rows are all in memory, and are
	// searched, sorted and paged here. With it they are one page of a list
	// the hub searches, sorts and cuts (`paged.svelte.ts`): the table then
	// only says what to ask for. A toolbar (search, the page's filters, the column picker, the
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
	import ChevronsUpDownIcon from '@lucide/svelte/icons/chevrons-up-down';
	import ColumnsIcon from '@lucide/svelte/icons/columns-3';
	import XIcon from '@lucide/svelte/icons/x';
	import { flushSync, untrack, type Snippet } from 'svelte';
	import ResizeHandle from '#lib/components/app/ResizeHandle.svelte';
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
	import { contextMenu } from '#lib/context-menu.svelte.js';
	import { folded, hasWords, searchWords } from '#lib/match.js';
	import type { Menu } from '#lib/menu.js';
	import { sizes } from '#lib/sizes.svelte.js';
	import { cn } from '#lib/utils.js';
	import Pager, { PAGE_SIZES } from './Pager.svelte';
	import SearchBox from './SearchBox.svelte';

	let {
		name,
		columns,
		rows,
		rowId,
		text,
		search = $bindable(''),
		sort = $bindable(''),
		page = $bindable(1),
		size = $bindable(PAGE_SIZES[0]),
		hidden = $bindable([]),
		shed = [],
		selected = $bindable([]),
		width = $bindable(0),
		total,
		offset,
		loading = false,
		busy = false,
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
		menu,
		card,
		cardBelow = 640
	}: {
		/** What its columns' widths are kept under in this browser: one per table of the panel. */
		name: string;
		columns: ColumnDef<T>[];
		/** The rows after the page's own filters; with `total`, the page's alone. */
		rows: T[];
		rowId: (row: T) => string;
		/** Rows of the whole list, when the hub pages it. Its search box is
		 * always there, it sorts by one column, and ticks are the page's. */
		total?: number;
		/** Where `rows` start in that list: the last answer's, not the page asked for. */
		offset?: number;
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
		/** Columns without room at this `width`, whose content the page shows
		 * under their neighbours: not drawn, and not offered in the picker. */
		shed?: string[];
		/** The ids of the ticked rows. */
		selected?: string[];
		/** Out only: the table's own width in pixels, for a page that sheds
		 * columns by it. */
		width?: number;
		/** The first load is still on its way. */
		loading?: boolean;
		/** Other rows are on their way (another page, another search): these are dimmed. */
		busy?: boolean;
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
		/** What can be done with a row, on a right click. Its last column is to
		 * have the same behind a "…" (`app/MoreButton.svelte`). */
		menu?: (row: T) => Menu | null;
		/** A row as a card, for a width too small for the columns. */
		card?: Snippet<[T]>;
		/** Below this many pixels of its own width the rows are cards. */
		cardBelow?: number;
	} = $props();

	const remote = $derived(total !== undefined);
	const words = $derived(searchWords(search));
	const texts = $derived(text && !remote ? rows.map((row) => folded(text(row))) : []);
	const found = $derived(
		texts.length && words.length ? rows.filter((_, index) => hasWords(texts[index], words)) : rows
	);
	/** Rows that match, over every page. */
	const count = $derived(total ?? found.length);
	const sorting = $derived<SortingState>(decodeSort(sort));
	const visibility = $derived<VisibilityState>(
		Object.fromEntries([...hidden, ...shed].map((id) => [id, false]))
	);
	const selection = $derived<RowSelectionState>(
		Object.fromEntries(selected.map((id) => [id, true]))
	);
	const pages = $derived(Math.max(1, Math.ceil(count / size)));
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
		get enableMultiSort() {
			return !remote;
		},
		get manualSorting() {
			return remote;
		},
		get manualPagination() {
			return remote;
		},
		get rowCount() {
			return total;
		},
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
			// NOTE: a shed one stays what the reader made it
			hidden = Object.keys(next).filter(
				(id) => next[id] === false && (!shed.includes(id) || hidden.includes(id))
			);
		},
		onRowSelectionChange: (updater) => {
			const next = apply(updater, selection);
			selected = Object.keys(next).filter((id) => next[id]);
		},
		getCoreRowModel: getCoreRowModel(),
		getSortedRowModel: getSortedRowModel(),
		getPaginationRowModel: getPaginationRowModel()
	});

	// The widths. A table's columns share its room by what is in them, so one
	// dragged alone would push the others about: the first drag holds them all
	// where they are, and the last takes what is over. With each at its usual
	// width again the table goes back to sharing.
	let head = $state<HTMLElement | null>(null);
	const sizeName = (id: string) => `table.${name}.${id}`;
	const shownIds = $derived(table.getVisibleLeafColumns().map((column) => column.id));
	/** The columns that are held: all but the last. */
	const heldIds = $derived(shownIds.slice(0, -1));
	const resized = $derived(
		table.getAllLeafColumns().some((column) => sizes.of(sizeName(column.id)) !== undefined)
	);

	const held = $derived(heldIds.some((id) => sizes.of(sizeName(id)) !== undefined));

	function widthOf(id: string): string | undefined {
		// NOTE: over a fixed width the last may have: with none left that takes
		// what is over, the browser hands it to every column
		if (held && id === shownIds.at(-1)) return 'width:auto;min-width:2.25rem';
		const size = heldIds.includes(id) ? sizes.of(sizeName(id)) : undefined;
		return size === undefined
			? undefined
			: `width:${size}rem;min-width:${size}rem;max-width:${size}rem;overflow:hidden;text-overflow:ellipsis`;
	}

	const rem = () => parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
	/** The columns' widths in the page, in pixels. */
	const measured = (): Record<string, number> =>
		Object.fromEntries(
			[...(head?.querySelectorAll<HTMLElement>('[data-column-id]') ?? [])].map((cell) => [
				cell.dataset.columnId ?? '',
				cell.getBoundingClientRect().width
			])
		);

	/** Holds every column where it is, and returns what lets go of them again. */
	function hold(): () => void {
		const [widths, unit] = [measured(), rem()];
		const loose = heldIds.filter((id) => sizes.of(sizeName(id)) === undefined);
		const names = loose.map(sizeName);
		loose.forEach((id) => sizes.show(sizeName(id), widths[id] / unit));
		sizes.keep(...names);
		return () => {
			names.forEach((key) => sizes.show(key, undefined));
			sizes.keep(...names);
		};
	}

	/** The widths with nothing held. */
	function usual(): Record<string, number> {
		const kept = heldIds.map((id) => [sizeName(id), sizes.of(sizeName(id))] as const);
		// NOTE: a table that fits for a moment loses how far it was scrolled
		const box = head?.closest('[data-slot=table-container]');
		const left = box?.scrollLeft ?? 0;
		flushSync(() => kept.forEach(([key]) => sizes.show(key, undefined)));
		const widths = measured();
		flushSync(() => kept.forEach(([key, size]) => sizes.show(key, size)));
		if (box) box.scrollLeft = left;
		return widths;
	}

	function share() {
		const keys = table.getAllLeafColumns().map((column) => sizeName(column.id));
		keys.forEach((key) => sizes.show(key, undefined));
		sizes.keep(...keys);
	}

	/** Shares again once every column is at its usual width. */
	function settle() {
		const [widths, unit] = [usual(), rem()];
		const off = (id: string) => {
			const size = sizes.of(sizeName(id));
			return size === undefined ? 0 : Math.abs(size * unit - widths[id]);
		};
		if (heldIds.every((id) => off(id) < 1)) share();
	}

	const sortable = $derived(table.getAllLeafColumns().filter((column) => column.getCanSort()));
	const nameOf = (column: (typeof sortable)[number]) => column.columnDef.meta?.label ?? column.id;

	// never a page past the last one, never a tick on a row that is gone
	$effect(() => {
		if (!loading && !busy && page > pages) page = pages;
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
	data-rows={count}
	data-page={page}
	data-layout={cards ? 'cards' : 'table'}
	aria-busy={loading || busy}
>
	<div class="flex flex-wrap items-center gap-2">
		{#if text || remote}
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
							.filter((column) => column.getCanHide() && !shed.includes(column.id)) as column (column.id)}
							<DropdownMenu.CheckboxItem
								checked={column.getIsVisible()}
								onCheckedChange={(on) => column.toggleVisibility(on)}
								closeOnSelect={false}
								data-column={column.id}
							>
								{column.columnDef.meta?.label ?? column.id}
							</DropdownMenu.CheckboxItem>
						{/each}
						{#if resized}
							<DropdownMenu.Separator />
							<DropdownMenu.Item onSelect={share} data-testid="table-widths">
								Usual widths
							</DropdownMenu.Item>
						{/if}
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
			<ul
				class={cn('flex flex-col gap-2 transition-opacity', busy && 'opacity-60')}
				aria-label={label}
			>
				{#each table.getRowModel().rows as row (row.id)}
					<li
						class={cn(
							'flex min-w-0 gap-2 rounded-lg border bg-card p-3 text-sm',
							selection[row.id] && 'border-primary/50',
							'data-menu-open:border-ring',
							rowClass?.(row.original)
						)}
						data-row={row.id}
						{@attach menu && contextMenu(() => menu(row.original))}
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
		<div class={cn('overflow-x-auto rounded-md border transition-opacity', busy && 'opacity-60')}>
			<Table.Root aria-label={label}>
				<Table.Header class="bg-muted/50" bind:ref={head}>
					{#each table.getHeaderGroups() as group (group.id)}
						<Table.Row class="hover:bg-transparent">
							{#each group.headers as header (header.id)}
								{@const column = header.column}
								{@const order = column.getIsSorted()}
								{@const edge = heldIds.includes(column.id) && column.id !== tick.id}
								<Table.Head
									class={cn(
										'relative h-8 text-xs whitespace-nowrap text-muted-foreground',
										edge && 'pr-3 pointer-coarse:pr-4',
										column.columnDef.meta?.headClass
									)}
									style={widthOf(column.id)}
									data-column-id={column.id}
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
									{#if edge}
										<ResizeHandle
											cell
											name={sizeName(column.id)}
											label={column.columnDef.meta?.label ?? column.id}
											edge="right"
											min={3}
											max={60}
											usual={() => usual()[column.id]}
											ongrab={hold}
											onreset={settle}
										/>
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
								class={cn('align-top data-menu-open:bg-muted', rowClass?.(row.original))}
								data-state={selection[row.id] ? 'selected' : undefined}
								data-row={row.id}
								{@attach menu && contextMenu(() => menu(row.original))}
							>
								{#each row.getVisibleCells() as cell (cell.id)}
									<Table.Cell
										class={cn('py-1.5', cell.column.columnDef.meta?.cellClass)}
										style={widthOf(cell.column.id)}
									>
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

	{#if !loading && count}
		<Pager
			bind:page
			bind:size
			total={count}
			{offset}
			{noun}
			{nouns}
			note={found.length !== rows.length
				? `${rows.length - found.length} hidden by the search`
				: undefined}
		/>
	{/if}
</div>
