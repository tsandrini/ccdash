<script lang="ts">
	// What a token is to hold: a preset or a set of its own as a choice
	// that is seen, never a guess, and the picker under it. A preset fills
	// the picker with what it holds now; a box changed moves the choice to
	// the set. The caller hands out only what it holds itself: a preset it
	// lacks a part of cannot be chosen, and says what is missing.
	//
	// What the request then says of it is `grantBody` (`lib/permissions/grant.ts`).
	import { offFor } from '#lib/access.js';
	import { access } from '#lib/access.svelte.js';
	import type { Permission } from '#lib/api/types.js';
	import { PRESETS } from '#lib/permissions.js';
	import {
		lacking,
		OWN_SET,
		whyNotGrant,
		type Choice,
		type Grant
	} from '#lib/permissions/grant.js';
	import { cn } from '#lib/utils.js';
	import PermissionsPicker from './PermissionsPicker.svelte';

	let {
		grant = $bindable(),
		saved = null,
		disabled = false
	}: {
		/** The grant being edited. */
		grant: Grant;
		/** What the token holds now, for the `+N −M` marks; null for a new token. */
		saved?: Grant | null;
		/** Nothing can be changed. */
		disabled?: boolean;
	} = $props();

	const uid = $props.id();
	const held = $derived(new Set<Permission>(access.me?.codes));

	type Option = {
		value: Choice;
		label: string;
		help: string;
		/** Why it cannot be chosen: in full, and as a line on the page. */
		why?: string;
		line?: string;
	};
	const options = $derived<Option[]>([
		...PRESETS.map((preset) => {
			const missing = lacking(preset.codes, held);
			return {
				value: preset.name,
				label: preset.label,
				help: preset.description,
				why: whyNotGrant(access.who, missing),
				line: whyNotGrant(access.who, missing, 3)
			};
		}),
		{ value: OWN_SET, label: 'A set of its own', help: 'What is picked below, and no more' }
	]);

	function choose(choice: Choice) {
		const preset = PRESETS.find((p) => p.name === choice);
		// NOTE: a set starts from what is shown, so a preset is also the way to fill one
		grant = { choice, codes: preset ? [...preset.codes] : grant.codes };
	}
</script>

<fieldset class="grid min-w-0 gap-3" data-testid="grant-field">
	<legend class="mb-2 text-sm font-medium">What it may do</legend>
	<div class="grid gap-2">
		{#each options as option (option.value)}
			<label
				class={cn('flex items-start gap-2 text-sm', option.why && 'cursor-not-allowed')}
				title={option.why}
			>
				<input
					type="radio"
					name="{uid}-grant"
					value={option.value}
					class="mt-1"
					checked={grant.choice === option.value}
					{disabled}
					onchange={() => choose(option.value)}
					{...offFor(option.why)}
				/>
				<span class="flex min-w-0 flex-col">
					<span class={option.why ? 'opacity-60' : ''}>{option.label}</span>
					<span class={cn('text-xs text-muted-foreground', option.why && 'opacity-60')}>
						{option.help}
					</span>
					{#if option.line}
						<span class="text-xs break-words text-muted-foreground" data-testid="grant-preset-off">
							{option.line}
						</span>
					{/if}
				</span>
			</label>
		{/each}
	</div>
	<p class="text-xs text-muted-foreground">
		A preset follows the catalogue: a permission added to it later is the token's too. A set of its
		own stays as picked.
	</p>
	<PermissionsPicker
		selected={grant.codes}
		initial={saved?.codes ?? null}
		{held}
		who={access.who}
		{disabled}
		onpick={(codes) => (grant = { choice: OWN_SET, codes })}
	/>
</fieldset>
