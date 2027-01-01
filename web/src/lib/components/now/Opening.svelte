<script lang="ts">
	// The head of the Now page: how things stand in a sentence, and the
	// places to start something in, the last ones worked in first.
	import PlusIcon from '@lucide/svelte/icons/plus';
	import { Button } from '#lib/components/ui/button/index.js';
	import { noHost } from '#lib/issue-menu.js';
	import { live } from '#lib/live/store.svelte.js';
	import { headline, type Spot } from '#lib/now.js';
	import { starter } from '#lib/starter.svelte.js';

	let { waiting, working, spots }: { waiting: number; working: number; spots: Spot[] } = $props();

	const said = $derived(headline(waiting, working));
	const date = new Intl.DateTimeFormat('en', { weekday: 'long', day: 'numeric', month: 'long' });
</script>

<div class="flex flex-col gap-3 px-1 pt-1 @3xl/now:pt-3">
	<div>
		<p class="text-xs text-muted-foreground">{date.format(live.now)}</p>
		<p
			class="text-xl leading-snug font-semibold tracking-tight text-balance @3xl/now:text-2xl"
			data-testid="now-headline"
		>
			{said[0]}
			<span class={waiting ? '' : 'text-muted-foreground'}>{said[1]}</span>
		</p>
	</div>
	<div class="flex flex-wrap items-center gap-1.5" role="group" aria-label="Start a session in">
		{#if spots.length}<span class="mr-1 text-xs text-muted-foreground">New session in</span>{/if}
		{#each spots as s (`${s.workspace}/${s.project}`)}
			<Button
				variant="outline"
				size="sm"
				class="max-w-52 pointer-coarse:h-9"
				needs="sessions:launch"
				disabled={Boolean(noHost())}
				title={noHost() ?? `Start a session in ${s.project ?? live.wsName(s.workspace)}`}
				onclick={() => starter.show({ ws: s.workspace, project: s.project })}
				><PlusIcon /><span class="truncate">{s.project ?? live.wsName(s.workspace)}</span></Button
			>
		{/each}
	</div>
</div>
