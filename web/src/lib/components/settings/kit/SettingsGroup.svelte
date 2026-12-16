<script lang="ts">
	// A group of settings as one card: a heading that names its subject and
	// says where its values live, and under it the rows. A click on the
	// heading folds the rows away, and the device remembers. A group whose
	// subject one setting switches on (`master`: vim mode) has that setting
	// in its heading and is folded while it is off: its rows are of no
	// interest then.
	import type { Snippet } from 'svelte';
	import { untrack } from 'svelte';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import { page } from '$app/state';
	import { folds } from '#lib/folds.svelte.js';
	import { access } from '#lib/access.svelte.js';
	import { definitionOf } from '#lib/settings.svelte.js';
	import { cn } from '#lib/utils.js';
	import { provideGroup } from './group.js';
	import { placeHere } from './place.js';
	import ResetLink from './ResetLink.svelte';
	import SettingControl from './SettingControl.svelte';
	import SettingName from './SettingName.svelte';
	import Where from './Where.svelte';

	let {
		id,
		title,
		where,
		description,
		master,
		on,
		children
	}: {
		/** Names the group: for what this device keeps folded, and for tests. */
		id: string;
		title: string;
		/** Where the group's settings live; a row that differs says so itself. */
		where?: 'shared' | 'device' | 'file';
		/** A sentence or two under the heading; by default the master's help. */
		description?: Snippet;
		/** The shared setting that switches the group's subject on, shown in the heading. */
		master?: string;
		/** Whether the master means "on" here; by default whether it is `true`. */
		on?: boolean;
		/** The group's `SettingRow`s. */
		children: Snippet;
	} = $props();

	const uid = $props.id();
	const here = placeHere();
	const place = $derived(here());
	const def = $derived(master ? definitionOf(master) : null);
	/** Why this token cannot change the master (a shared setting). */
	const locked = $derived(master ? access.why('settings:write') : undefined);
	const active = $derived(on ?? (master ? place.get(master) === true : true));
	const open = $derived(!(folds.of(id) ?? !active));
	/** The control stays beside the heading on a narrow screen too. */
	const small = $derived(def?.kind.type === 'switch');

	function toggle() {
		const next = !open;
		// NOTE: back at how it comes, nothing is kept: the group follows its master again
		folds.set(id, next === active ? undefined : !next);
	}

	/** No slide when a row asked to be shown: it is scrolled to at once. */
	let instant = $state(false);
	provideGroup({
		reveal() {
			if (open) return;
			instant = true;
			folds.set(id, active ? undefined : false);
			setTimeout(() => (instant = false), 50);
		}
	});

	/** The address points at the master: the heading is brought into view and marked. */
	const aimed = $derived(Boolean(master) && page.url.hash === `#${master}`);
	let card = $state<HTMLElement | null>(null);
	$effect(() => {
		if (aimed) untrack(() => card)?.scrollIntoView({ block: 'center' });
	});
</script>

<section
	bind:this={card}
	id={master}
	class="min-w-0 overflow-hidden rounded-lg border bg-background"
	data-testid="settings-group"
	data-group={id}
	data-setting={master}
	data-open={open}
>
	<header
		class={cn(
			'flex gap-x-6 gap-y-2 bg-muted/40 px-3 py-2.5 transition-colors duration-700',
			open && 'border-b',
			aimed && 'bg-warning/15',
			master && !small ? 'flex-col sm:flex-row sm:items-start' : 'items-start'
		)}
	>
		<div class="min-w-0 flex-1">
			<div class="flex flex-wrap items-center gap-x-2 gap-y-0.5">
				<h2 class="text-base font-semibold">
					<button
						type="button"
						class="flex items-center gap-1 rounded text-left"
						aria-expanded={open}
						aria-controls="{uid}-rows"
						data-testid="settings-group-fold"
						onclick={toggle}
					>
						<ChevronRightIcon
							class={cn(
								'size-4 shrink-0 text-muted-foreground transition-transform duration-150 motion-reduce:transition-none',
								open && 'rotate-90'
							)}
						/>
						{title}
					</button>
				</h2>
				{#if master}<SettingName name={master} />{/if}
				{#if where}<Where {where} />{/if}
				{#if master && place.isSet(master)}
					<ResetLink
						{locked}
						onreset={() => {
							folds.set(id, undefined);
							void place.reset(master);
						}}
					/>
				{/if}
			</div>
			{#if description && (open || master)}
				<p class="mt-0.5 pl-5 text-sm text-muted-foreground">{@render description()}</p>
			{:else if def?.help}
				<p class="mt-0.5 pl-5 text-sm text-muted-foreground">{def.help}</p>
			{/if}
			{#if master && place.errors[master]}
				<p class="mt-1 pl-5 text-xs text-destructive" role="alert">{place.errors[master]}</p>
			{/if}
		</div>
		{#if master && def}
			<div
				class={cn('min-w-0', small ? 'shrink-0' : 'pl-5 sm:max-w-[55%] sm:shrink-0 sm:pl-0')}
				title={locked}
				data-denied={locked === undefined ? undefined : ''}
			>
				<SettingControl
					kind={def.kind}
					value={place.get(master)}
					label={def.label}
					disabled={locked !== undefined}
					onchange={(value) => {
						// NOTE: the group follows the master again, whatever a click had left
						folds.set(id, undefined);
						void place.set(master, value);
					}}
				/>
			</div>
		{/if}
	</header>
	<div
		id="{uid}-rows"
		class={cn(
			'grid',
			open ? 'grid-rows-[1fr]' : 'grid-rows-[0fr]',
			!instant &&
				'transition-[grid-template-rows] duration-150 ease-out motion-reduce:transition-none'
		)}
	>
		<div class="min-h-0 overflow-hidden" inert={!open}>
			<div class="divide-y px-3">
				{@render children()}
			</div>
		</div>
	</div>
</section>
