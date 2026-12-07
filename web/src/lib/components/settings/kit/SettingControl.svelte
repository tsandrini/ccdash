<script lang="ts">
	// The control of a setting, drawn from its kind: a switch, a number
	// with its unit, a few choices as buttons, one line of text, a longer
	// text or a list. A
	// change is given at once, but for what is written in several strokes
	// (a text, a list), which is given on Save.
	import type { SettingKind } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import ListControl from './ListControl.svelte';
	import TextControl from './TextControl.svelte';

	let {
		kind,
		value,
		label,
		disabled = false,
		onchange
	}: {
		kind: SettingKind;
		value: unknown;
		/** The setting's name, for the control's accessible name. */
		label: string;
		disabled?: boolean;
		onchange: (value: unknown) => void;
	} = $props();
</script>

{#if kind.type === 'switch'}
	<Switch
		checked={value === true}
		{disabled}
		aria-label={label}
		onCheckedChange={(on) => onchange(on)}
	/>
{:else if kind.type === 'choice'}
	<div class="flex flex-wrap gap-1.5 sm:justify-end" role="group" aria-label={label}>
		{#each kind.options as option (option.value)}
			<Button
				variant={option.value === value ? 'default' : 'outline'}
				size="sm"
				{disabled}
				aria-pressed={option.value === value}
				onclick={() => onchange(option.value)}>{option.label}</Button
			>
		{/each}
	</div>
{:else if kind.type === 'number'}
	<span class="flex items-center gap-2 sm:justify-end">
		<Input
			type="number"
			value={String(value ?? '')}
			{disabled}
			min={kind.min}
			max={kind.max}
			step="1"
			inputmode="numeric"
			aria-label="{label}, in {kind.unit}"
			class="h-8 w-24 text-right tabular-nums"
			onchange={(e) => {
				const n = Number(e.currentTarget.value);
				// NOTE: a field left empty or with letters goes back to what the setting is
				if (e.currentTarget.value.trim() && Number.isFinite(n)) onchange(Math.round(n));
				else e.currentTarget.value = String(value ?? '');
			}}
		/>
		<span class="text-sm text-muted-foreground">{kind.unit}</span>
	</span>
{:else if kind.type === 'text' && !kind.multiline}
	<Input
		value={String(value ?? '')}
		{disabled}
		maxlength={kind.max}
		spellcheck={false}
		aria-label={label}
		class="h-8 {kind.code ? 'font-mono' : ''}"
		onchange={(e) => onchange(e.currentTarget.value)}
	/>
{:else if kind.type === 'text'}
	<TextControl
		value={String(value ?? '')}
		{label}
		{disabled}
		max={kind.max}
		code={kind.code}
		{onchange}
	/>
{:else if kind.type === 'list'}
	<ListControl
		value={Array.isArray(value) ? (value as string[]) : []}
		{label}
		{disabled}
		max={kind.max}
		maxItems={kind.max_items}
		{onchange}
	/>
{/if}
