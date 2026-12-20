<script lang="ts">
	// A shared setting as a row: its words and control come from its
	// definition, its value from the hub and goes back there. On a
	// workspace's or a project's page the row is about that place: it says
	// where its value comes from, a change sets it there, and Reset gives
	// it back to the place above. A setting with an editor of its own gives
	// it as the row's content. For a token without `settings:write` the row
	// is read-only and says why (an editor of its own switches itself off);
	// so is a list of workspaces for a token held to some, which reads it
	// without the others and would write it back without them.
	import type { Snippet } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { definitionOf } from '#lib/settings.svelte.js';
	import LowerPlaces from './LowerPlaces.svelte';
	import { originOf } from '#lib/settings.js';
	import { placeHere } from './place.js';
	import SettingControl from './SettingControl.svelte';
	import SettingRow from './SettingRow.svelte';

	let {
		key,
		disabled = false,
		wide,
		note,
		children
	}: {
		/** The setting's key, as the hub defines it (`composer.vim`). */
		key: string;
		disabled?: boolean;
		/** The control under the words; by default for a longer text and a list. */
		wide?: boolean;
		note?: Snippet;
		/** An editor of its own instead of the kind's control. */
		children?: Snippet;
	} = $props();

	const here = placeHere();
	const place = $derived(here());
	const locked = $derived(access.why('settings:write'));
	const def = $derived(definitionOf(key));
	const held = $derived(
		def.workspaces ? access.held('change a setting that lists workspaces') : undefined
	);
	const kind = $derived(def.kind);
	const under = $derived(
		wide ??
			(kind.type === 'list' || kind.type === 'custom' || (kind.type === 'text' && kind.multiline))
	);
	const narrow = $derived(place.scope !== 'everywhere');
	/** Some narrower place inside this one has its own value: the row names them. */
	const lowerHere = $derived(place.lower(key).length > 0);
	/** Beside the name: where the value comes from, or that narrower places can have their own. */
	const origin = $derived(
		narrow
			? originOf(place.from(key), place.scope)
			: def.scopes.length > 1
				? def.scopes.includes('project')
					? {
							text: 'Per workspace or project',
							own: false,
							title: 'A workspace or a project can have its own value, on its Settings tab'
						}
					: {
							text: 'Per workspace',
							own: false,
							title: 'A workspace can have its own value, on its Settings tab'
						}
				: undefined
	);
</script>

<SettingRow
	id={key}
	name={key}
	label={def.label}
	help={def.help}
	wide={under}
	small={kind.type === 'switch'}
	changed={place.isSet(key)}
	onreset={() => place.reset(key)}
	resetTitle={narrow ? 'Back to what the place above has' : undefined}
	{origin}
	error={place.errors[key] ?? ''}
	{locked}
	{held}
	note={lowerHere || note || held ? notes : undefined}
>
	{#if children}
		{@render children()}
	{:else}
		<SettingControl
			{kind}
			value={place.get(key)}
			label={def.label}
			disabled={disabled || locked !== undefined || held !== undefined}
			onchange={(value) => place.set(key, value)}
		/>
	{/if}
</SettingRow>

{#snippet notes()}
	{@render note?.()}
	{#if held}
		<p data-testid="setting-held">{held}. The list is shown without the others.</p>
	{/if}
	{#if lowerHere}<LowerPlaces {key} {place} />{/if}
{/snippet}
