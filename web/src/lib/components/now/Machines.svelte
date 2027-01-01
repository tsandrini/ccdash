<script lang="ts">
	// The machines, a line each: what runs on it and how busy it is, and in
	// its place what is wrong with it. One that sleeps can be woken here.
	import PowerIcon from '@lucide/svelte/icons/power';
	import { access } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { wakeMachine } from '#lib/api/index.js';
	import type { HostStatus, Session } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { canWake, fmtPct, isAsleep, share, stateLine } from '#lib/machines.js';
	import { useTerminals } from '#lib/terminals.svelte.js';
	import { told } from '#lib/told.svelte.js';
	import { troubles } from '#lib/now.js';
	import Section from './Section.svelte';

	let { hosts, sessions }: { hosts: HostStatus[]; sessions: Session[] } = $props();

	const shells = useTerminals();
	const open = $derived(shells.shells.filter((s) => hosts.some((h) => h.name === s.host)));
	let waking = $state('');

	const running = (h: HostStatus) =>
		sessions.filter((s) => s.host === h.name && s.activity !== 'gone' && !s.asleep).length;
	const load = (h: HostStatus) => {
		const m = h.machine;
		if (!m) return '';
		return [
			m.cpu.usage_pct === null ? null : `CPU ${fmtPct(m.cpu.usage_pct)}`,
			m.memory.total ? `memory ${fmtPct(share(m.memory.used, m.memory.total))}` : null
		]
			.filter(Boolean)
			.join(' · ');
	};

	async function wake(host: string) {
		waking = host;
		try {
			live.putHost((await wakeMachine(host)).host);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else told.say(`${host}: ${(e as Error).message}`, true);
		} finally {
			waking = '';
		}
	}
</script>

<Section title="Machines" href="/machines" testid="now-machines">
	<ul class="divide-y overflow-hidden rounded-xl border bg-card text-sm">
		{#each hosts as h (h.name)}
			{@const up = h.connected && !isAsleep(h)}
			{@const wrong = up ? troubles(h.machine) : []}
			<li class="relative flex min-w-0 items-center gap-2.5 px-3 py-2 hover:bg-accent/50">
				<i
					class="size-2 shrink-0 rounded-full {up
						? wrong.length
							? 'bg-warning'
							: 'bg-good'
						: isAsleep(h)
							? 'bg-idle'
							: 'bg-critical'}"
					aria-hidden="true"
				></i>
				<div class="flex min-w-0 flex-1 flex-col">
					<span class="flex min-w-0 items-baseline gap-2">
						<a
							href="/machines/{encodeURIComponent(h.name)}"
							class="min-w-0 truncate font-medium after:absolute after:inset-0">{h.name}</a
						>
						{#if up}<span class="ml-auto shrink-0 text-xs text-muted-foreground tabular-nums"
								>{running(h) ? `${running(h)} running` : 'nothing runs'}</span
							>{/if}
					</span>
					<span class="truncate text-xs {wrong.length ? 'font-medium' : 'text-muted-foreground'}"
						>{up ? wrong.join(' · ') || load(h) : stateLine(h, live.now, live.hub)}</span
					>
				</div>
				{#if canWake(h, live.now)}
					<Button
						variant="outline"
						size="xs"
						class="relative z-10 pointer-coarse:h-8"
						needs="machines:power"
						disabled={waking === h.name}
						onclick={() => wake(h.name)}><PowerIcon /> Wake</Button
					>
				{/if}
			</li>
		{/each}
		{#if open.length && access.can('shells:read')}
			<li>
				<a
					href="/terminals"
					class="flex px-3 py-2 text-xs text-muted-foreground hover:bg-accent/50 hover:text-foreground"
					>{plural(open.length, 'shell')} open</a
				>
			</li>
		{/if}
	</ul>
</Section>
