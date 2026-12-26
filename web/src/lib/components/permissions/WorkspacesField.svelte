<script lang="ts">
	// What a token is to see: every workspace, or the ones ticked. The
	// caller hands out only what it sees itself: the hub's workspaces are
	// those it sees, and one held to some cannot choose "All". Under the
	// boxes, the one line that says a limit is no wall for a permission
	// marked "more".
	//
	// What the request then says of it is `limitBody` and `limitChange`
	// (`lib/permissions/sight.ts`).
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import { offBecause } from '#lib/access.js';
	import { access } from '#lib/access.svelte.js';
	import type { Permission } from '#lib/api/types.js';
	import { live } from '#lib/live/store.svelte.js';
	import { PERMISSIONS } from '#lib/permissions.js';
	import { spoken } from '#lib/permissions/hints.js';
	import {
		offered,
		reaching,
		reachWarning,
		startingLimit,
		ticked,
		whyNotAll,
		type Limit
	} from '#lib/permissions/sight.js';
	import { cn } from '#lib/utils.js';

	let {
		limit = $bindable(),
		saved = null,
		codes,
		disabled = false
	}: {
		/** The limit being edited: the names ticked, or null for all. */
		limit: Limit;
		/** The limit the token has, whose names stay offered; null for a new
		 * token and for one that sees all. */
		saved?: Limit;
		/** What the token is to hold: a permission marked "more" among them
		 * reaches beyond the workspaces ticked. */
		codes: readonly Permission[];
		/** Nothing can be changed. */
		disabled?: boolean;
	} = $props();

	const uid = $props.id();
	const own = $derived(access.me?.workspaces ?? null);
	const options = $derived(offered(live.workspaces, saved));
	const order = $derived(options.map((o) => o.name));
	/** Why "All workspaces" cannot be chosen; nothing for a caller that sees all. */
	const notAll = $derived(whyNotAll(access.who, live.wsNames(own)));
	const warning = $derived(reachWarning(live.wsNames(limit), codes, PERMISSIONS));
	const beyond = $derived(reaching(codes, PERMISSIONS).map(spoken).join('\n'));
	/** The names last ticked: back when "Only these" is chosen again. */
	let kept = $state<string[] | null>(null);

	function all() {
		if (limit !== null) kept = limit;
		limit = null;
	}

	function some() {
		if (limit !== null) return;
		// NOTE: a list starts from what was ticked before, else from the token's or the caller's own
		limit = kept ?? startingLimit(saved ?? own) ?? [];
	}
</script>

<fieldset class="grid min-w-0 gap-2" data-testid="sight-field">
	<legend class="mb-2 text-sm font-medium">What it sees</legend>
	<label
		class={cn('flex items-start gap-2 text-sm', notAll && 'cursor-not-allowed')}
		title={notAll}
	>
		<input
			type="radio"
			name="{uid}-sight"
			value="all"
			class="mt-1"
			checked={limit === null}
			{disabled}
			onchange={all}
			{...offBecause(notAll)}
		/>
		<span class="flex min-w-0 flex-col">
			<span class={notAll ? 'opacity-60' : ''}>All workspaces</span>
			<span class={cn('text-xs text-muted-foreground', notAll && 'opacity-60')}>
				Every workspace of the hub, also one added later
			</span>
			{#if notAll}
				<span class="text-xs break-words text-muted-foreground" data-testid="sight-all-off">
					{notAll}.
				</span>
			{/if}
		</span>
	</label>
	<label class="flex items-start gap-2 text-sm">
		<input
			type="radio"
			name="{uid}-sight"
			value="some"
			class="mt-1"
			checked={limit !== null}
			{disabled}
			onchange={some}
		/>
		<span class="flex min-w-0 flex-col">
			<span>Only these</span>
			<span class="text-xs text-muted-foreground">
				Nothing of another workspace is in its answers or its notifications, and nothing that stands
				in none
			</span>
		</span>
	</label>
	{#if limit !== null}
		<ul class="ms-6 flex flex-wrap gap-x-4 gap-y-1.5" aria-label="The workspaces it sees">
			{#each options as option (option.name)}
				<li>
					<label class="flex items-center gap-2 text-sm">
						<input
							type="checkbox"
							data-workspace={option.name}
							checked={limit.includes(option.name)}
							{disabled}
							onchange={(e) =>
								(limit = ticked(limit ?? [], option.name, e.currentTarget.checked, order))}
						/>
						<span class="text-[0.8125rem]">{live.wsName(option.name)}</span>
						{#if option.gone}
							<span class="text-xs text-muted-foreground">(not on this hub: shows nothing)</span>
						{/if}
					</label>
				</li>
			{:else}
				<li class="text-sm text-muted-foreground">The hub has no workspace to tick.</li>
			{/each}
		</ul>
	{/if}
	{#if warning}
		<p
			class="flex items-start gap-2 rounded-md border border-warning/60 bg-warning/15 px-3 py-2 text-xs"
			role="note"
			title={beyond}
			data-testid="sight-warning"
		>
			<TriangleAlertIcon class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
			<span class="min-w-0">{warning}</span>
		</p>
	{/if}
</fieldset>
