<script lang="ts">
	// Every session in scope, grouped: needs you, working, parked, idle,
	// background agents, ended. Within a group the latest activity comes
	// first, or what the Sort menu says.
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import { background, Unauthorized } from '#lib/api/client.js';
	import { fetchHistory, type Lane, type Session } from '#lib/api/index.js';
	import SessionCard from '#lib/components/app/SessionCard.svelte';
	import SessionsTabs from '#lib/components/past/SessionsTabs.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { group, SESSION_SORTS, type SessionSort } from '#lib/session.js';
	import { ViewState } from '#lib/view.svelte.js';

	const STRIP_MS = 60 * 60_000;

	const view = new ViewState('sessions', { sort: 'latest' as string });
	const sort = $derived<SessionSort>(
		SESSION_SORTS.find(([id]) => id === view.value.sort)?.[0] ?? 'latest'
	);
	const sortLabel = $derived(SESSION_SORTS.find(([id]) => id === sort)?.[1] ?? '');
	const groups = $derived(
		group(
			live.list.filter((s) => scope.covers(s)),
			sort
		)
	);

	let lanes = $state(new Map<string, Lane>());

	async function loadRecent() {
		if (!live.ready) return;
		try {
			const data = await fetchHistory({ since: Math.round(live.now - STRIP_MS) });
			lanes = new Map(data.lanes.map((lane) => [lane.id, lane]));
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
		}
	}

	$effect(() => {
		if (!live.ready) return;
		loadRecent();
		const timer = setInterval(() => background(loadRecent), 60_000);
		return () => clearInterval(timer);
	});

	const sections = $derived<[string, Session[], string | null, boolean][]>([
		['Needs you', groups.needs, null, false],
		['Working', groups.working, null, false],
		[
			'Parked',
			groups.parked,
			'Your turn for over an hour: most likely done, so not counted as waiting on you.',
			false
		],
		['Idle', groups.idle, null, false],
		[
			'Background agents',
			groups.agents,
			'Started by Claude; they report to the session that started them.',
			false
		],
		['Ended', groups.gone, null, true]
	]);
</script>

<div class="@container mx-auto flex max-w-6xl flex-col gap-5 p-3 sm:p-4">
	<SessionsTabs>
		<DropdownMenu.Root>
			<DropdownMenu.Trigger>
				{#snippet child({ props })}
					<Button variant="ghost" size="sm" class="gap-1" data-testid="sessions-sort" {...props}>
						<span class="text-muted-foreground">Sort:</span>
						{sortLabel}
						<ChevronDownIcon class="size-3 opacity-60" />
					</Button>
				{/snippet}
			</DropdownMenu.Trigger>
			<DropdownMenu.Content align="end">
				<DropdownMenu.RadioGroup value={sort} onValueChange={(value) => (view.value.sort = value)}>
					{#each SESSION_SORTS as [id, name] (id)}
						<DropdownMenu.RadioItem value={id}>{name}</DropdownMenu.RadioItem>
					{/each}
				</DropdownMenu.RadioGroup>
			</DropdownMenu.Content>
		</DropdownMenu.Root>
	</SessionsTabs>
	{#if live.ready && !groups.all.length}
		<p class="p-6 text-center text-sm text-muted-foreground">
			No Claude Code sessions are running. <a
				class="underline underline-offset-2"
				href="/sessions/past">Past sessions</a
			> has every earlier one, to resume.
		</p>
	{/if}
	{#each sections as [title, sessions, note, collapsed] (title)}
		{#if sessions.length}
			<details class="group" open={!collapsed}>
				<summary
					class="flex cursor-pointer items-baseline gap-2 text-base font-semibold select-none"
				>
					{title}
					<span class="text-sm font-normal text-muted-foreground">{sessions.length}</span>
				</summary>
				{#if note}<p class="mt-1 text-xs text-muted-foreground">{note}</p>{/if}
				<div class="mt-2 grid grid-cols-1 gap-2 @xl:grid-cols-2 @5xl:grid-cols-3">
					{#each sessions as s (s.id)}
						<SessionCard session={s} lane={lanes.get(s.id)} />
					{/each}
				</div>
			</details>
		{/if}
	{/each}
	<p class="text-xs text-muted-foreground">Bars show the last hour.</p>
</div>
