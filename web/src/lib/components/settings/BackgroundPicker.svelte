<script lang="ts">
	// The backgrounds to pick from, each as it looks at the strength that is
	// set (the setting `appearance.background`).
	import { access } from '#lib/access.svelte.js';
	import type { SettingKind } from '#lib/api/types.js';
	import { definitionOf, shared } from '#lib/settings.svelte.js';

	const KEY = 'appearance.background';
	const def = definitionOf(KEY);
	const options = (def.kind as Extract<SettingKind, { type: 'choice' }>).options as {
		value: string;
		label: string;
	}[];
	const now = $derived(shared.get<string>(KEY));
	const locked = $derived(access.why('settings:write'));
</script>

<div
	class="grid grid-cols-2 gap-2 sm:grid-cols-4"
	role="group"
	aria-label={def.label}
	data-testid="background-picker"
>
	{#each options as { value, label } (value)}
		<button
			type="button"
			class="flex min-w-0 flex-col gap-1.5 rounded-lg border bg-card p-2 text-left text-sm font-medium transition-colors not-disabled:hover:bg-accent/40 disabled:opacity-60 {now ===
			value
				? 'border-primary ring-1 ring-primary'
				: ''}"
			aria-pressed={now === value}
			disabled={locked !== undefined}
			title={locked}
			onclick={() => shared.set(KEY, value)}
		>
			<span
				class="h-16 rounded border bg-background"
				data-back={value === 'none' ? undefined : value}
				data-back-strength={shared.get<string>('appearance.background_strength')}
				aria-hidden="true"
			></span>
			<span class="truncate">{label}</span>
		</button>
	{/each}
</div>
