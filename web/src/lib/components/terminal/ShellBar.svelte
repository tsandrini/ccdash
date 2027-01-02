<script lang="ts">
	// The bar of an open terminal: what its shell does, who else is on it,
	// how long it may sit idle, and its end. The same wherever a terminal
	// is open.
	import type { Snippet } from 'svelte';
	import CircleOffIcon from '@lucide/svelte/icons/circle-off';
	import TimerIcon from '@lucide/svelte/icons/timer';
	import UsersIcon from '@lucide/svelte/icons/users';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Popover from '#lib/components/ui/popover/index.js';
	import { fmtDuration } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { shared } from '#lib/settings.svelte.js';
	import { endsAt, IDLE_HOURS } from '#lib/shell-idle.js';
	import { ender, shellMenu, type ShellRef } from '#lib/shell-menu.svelte.js';
	import IdleTimeout from './IdleTimeout.svelte';
	import ShellState from './ShellState.svelte';
	import type TerminalView from './TerminalView.svelte';

	let {
		shell,
		view = undefined,
		children
	}: {
		shell: ShellRef;
		/** Its terminal, once there is one. */
		view?: TerminalView | undefined;
		/** What else can be done here, at the end. */
		children?: Snippet;
	} = $props();

	const viewers = $derived(view?.seat.viewers ?? []);
	const ends = $derived(shell.kept ? endsAt(shell.kept, shared.get<number>(IDLE_HOURS)) : null);
</script>

<div class="@container" data-testid="shell-bar">
	<div class="flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
		<span class="flex min-w-0 flex-1 items-center gap-1.5">
			{#if shell.kept}
				<ShellState shell={shell.kept} host={shell.host} />
				{#if ends !== null}
					<span class="hidden truncate tabular-nums @md:inline" data-testid="shell-ends"
						>· ends {ends > live.now ? `in ${fmtDuration(ends - live.now)}` : 'now'}</span
					>
				{/if}
			{:else}
				Starting…
			{/if}
		</span>
		{#if viewers.length > 1}
			<Popover.Root>
				<Popover.Trigger>
					{#snippet child({ props })}
						<Button
							{...props}
							variant="ghost"
							size="xs"
							aria-label="{viewers.length} browsers are on it"
							title="{viewers.length} browsers are on it"
							data-testid="shell-viewers"><UsersIcon /> {viewers.length}</Button
						>
					{/snippet}
				</Popover.Trigger>
				<Popover.Content align="end" class="w-64 gap-2 text-sm">
					<p class="font-medium">On this shell</p>
					<ul class="flex flex-col gap-1 text-xs">
						{#each viewers as v, i (i)}
							<li class="flex min-w-0 items-baseline gap-2">
								<span class="truncate">{v.name}</span>
								{#if v.you}<span class="shrink-0 text-muted-foreground">this one</span>{/if}
								{#if v.sizes}
									<span class="ml-auto shrink-0 text-muted-foreground">has the size</span>
								{/if}
							</li>
						{/each}
					</ul>
					<p class="text-xs text-muted-foreground">
						Everyone sees and types in the same shell. It has the size of the one it was last used
						from: click into it, or type, and that is this one.
					</p>
				</Popover.Content>
			</Popover.Root>
		{/if}
		<span class="flex shrink-0 items-center gap-1" title="Ended after this long idle">
			<TimerIcon class="size-3.5 @md:hidden" aria-hidden="true" />
			<span class="hidden @md:inline">Idle timeout</span>
			<IdleTimeout {shell} />
		</span>
		<span class="flex shrink-0 items-center">
			<Button
				variant="ghost"
				size="xs"
				disabled={!shell.id}
				needs="shells:use"
				title="End the shell"
				aria-label="End the shell"
				data-testid="terminal-end"
				onclick={() => ender.ask(shell)}
				><CircleOffIcon class="@md:hidden" /><span class="hidden @md:inline">End it…</span></Button
			>
			<MoreButton label="Actions for {shell.name}" menu={() => shellMenu(shell)} />
			{@render children?.()}
		</span>
	</div>
</div>
