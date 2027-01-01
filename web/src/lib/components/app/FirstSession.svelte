<script lang="ts">
	// What stands where sessions would be while there is none yet: one large
	// plus, and what is missing when no machine could take it.
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { access, needs } from '#lib/access.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { starter } from '#lib/starter.svelte.js';

	const machine = $derived(live.hosts.some((h) => h.connected && h.features.launch));
	const may = $derived(access.can('sessions:launch'));
</script>

<div
	class="flex h-full flex-col items-center justify-center gap-5 p-6 text-center"
	data-testid="first-session"
>
	<button
		type="button"
		class="flex size-24 items-center justify-center rounded-3xl border-2 border-dashed border-foreground/25 text-muted-foreground transition-colors enabled:hover:border-solid enabled:hover:border-foreground enabled:hover:bg-foreground enabled:hover:text-background disabled:opacity-50"
		aria-label="Start a session"
		disabled={!machine}
		onclick={() => starter.show({ ws: scope.current.ws[0] })}
		{...needs('sessions:launch')}><PlusIcon class="size-10" strokeWidth={1.5} /></button
	>
	<div class="flex max-w-sm flex-col gap-1">
		<p class="text-lg font-semibold">
			{scope.narrowed ? 'No session in what is picked' : 'Start your first session'}
		</p>
		<p class="text-sm text-muted-foreground">
			{#if !machine}
				No machine is connected yet. <a class="underline" href="/machines">Machines</a> says how one joins.
			{:else if !may}
				{access.why('sessions:launch')}
			{:else}
				Claude works on one of your machines, and the chat is here on every device. One you start in
				a terminal shows up as well.
			{/if}
		</p>
	</div>
</div>
