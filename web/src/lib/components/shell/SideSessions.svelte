<script lang="ts">
	// The open sessions in the pane: what needs you first, then what
	// works, then the rest; a dot for the state, a line each.
	import { page } from '$app/state';
	import { fmtDuration } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { ACTIVITY, group, label, shown, type Shown } from '#lib/session.js';
	import { cn } from '#lib/utils.js';

	const DOT: Partial<Record<Shown, string>> = {
		permission: 'bg-permission',
		your_turn: 'bg-your-turn',
		working: 'bg-working animate-pulse',
		parked: 'bg-parked'
	};

	const groups = $derived(group(live.list.filter((s) => scope.covers(s))));
	const lists = $derived(
		[
			{ name: 'Needs you', sessions: groups.needs },
			{ name: 'Working', sessions: groups.working },
			{ name: 'Open', sessions: [...groups.parked, ...groups.idle] }
		].filter((l) => l.sessions.length)
	);
</script>

<div class="flex flex-col gap-3" data-testid="side-sessions">
	{#each lists as list (list.name)}
		<section class="flex flex-col gap-px">
			<h3 class="px-2.5 pb-1 text-xs text-muted-foreground">{list.name}</h3>
			{#each list.sessions as s (s.id)}
				{@const active = page.url.pathname === `/sessions/${s.id}`}
				<a
					href="/sessions/{s.id}"
					aria-current={active ? 'page' : undefined}
					title="{label(s)} · {ACTIVITY[shown(s)].label} · {s.project ??
						s.workspace ??
						''} on {s.host}"
					class={cn(
						'flex items-center gap-2.5 rounded-md px-2.5 py-1.5 text-sm text-sidebar-foreground/80 hover:bg-sidebar-foreground/5 hover:text-sidebar-foreground',
						active && 'bg-sidebar-foreground/8 font-medium text-sidebar-foreground'
					)}
				>
					<i class="size-2 shrink-0 rounded-full {DOT[shown(s)] ?? 'bg-idle'}" aria-hidden="true"
					></i>
					<span class="min-w-0 flex-1 truncate">{label(s)}</span>
					<span class="shrink-0 text-xs text-muted-foreground tabular-nums"
						>{fmtDuration(Math.max(0, live.now - s.activity_since)).split(' ')[0]}</span
					>
				</a>
			{/each}
		</section>
	{/each}
</div>
