<!-- Ported from the author's own ACL module. -->
<script lang="ts">
	// The mark beside a permission that grants more than its line says:
	// "more" or "care", with what the mark means as its tooltip. The word
	// says it, the colour only helps to find it. Draws nothing for a
	// permission without a mark.
	import type { Hint } from '#lib/api/types.js';
	import * as Tooltip from '#lib/components/ui/tooltip/index.js';
	import { hintWords } from '#lib/permissions/hints.js';
	import { cn } from '#lib/utils.js';

	let {
		hint,
		tip = true
	}: {
		/** The catalogue's hint for the permission; null for none. */
		hint: Hint | null;
		/** Whether the meaning is its tooltip: off where the meaning is
		 * written beside it (the picker's legend). */
		tip?: boolean;
	} = $props();

	const words = $derived(hintWords(hint));
	const tones: Record<Hint, string> = {
		escalation: 'border-warning/60 bg-warning/20 text-foreground',
		sensitive: 'border-critical/40 bg-critical/10 text-critical'
	};
	const badge =
		'inline-flex shrink-0 items-center rounded-full border px-2 py-px text-[11px] font-semibold select-none';
</script>

{#if hint && words}
	{#if tip}
		<Tooltip.Provider delayDuration={150}>
			<Tooltip.Root>
				<!-- NOTE: no stop for Tab: the picker's legend says the same to a keyboard and a touch screen; -->
				<!-- and no `type`, which is a button's: the mark is a span, so that a click on it is the row's -->
				<Tooltip.Trigger tabindex={-1} type={null}>
					{#snippet child({ props })}
						<span {...props} class={cn(badge, 'cursor-help', tones[hint])} data-hint={hint}>
							{words.label}
						</span>
					{/snippet}
				</Tooltip.Trigger>
				<Tooltip.Content class="max-w-xs">{words.meaning}</Tooltip.Content>
			</Tooltip.Root>
		</Tooltip.Provider>
	{:else}
		<span class={cn(badge, tones[hint])} data-hint={hint}>{words.label}</span>
	{/if}
{/if}
