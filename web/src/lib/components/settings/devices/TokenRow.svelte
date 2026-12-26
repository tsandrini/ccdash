<script lang="ts">
	// A device or a key in the list of Settings › Devices: its name (renamed
	// in place), its kind, what it may do (a click lists it), the
	// workspaces it is held to, whether it works, and what can be done to
	// it. An action the hub would refuse is off with the reason: without
	// `devices:manage` all of them, and for what the token is the ones
	// `whyOff` names.
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import { offBecause } from '#lib/access.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { relabelToken, type Token } from '#lib/api/index.js';
	import { Badge, badgeVariants } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { fmtDuration, fmtStamp } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { grantLabel } from '#lib/permissions.js';
	import { seesLabel, seesTitle } from '#lib/permissions/sight.js';
	import {
		statusLabel,
		tokenStatus,
		whyOff,
		type Onlooker,
		type RowAction
	} from '#lib/permissions/tokens.js';
	import { deviceName } from '#lib/settings.js';
	import { cn } from '#lib/utils.js';

	let {
		token: t,
		onlooker,
		pushOn = false,
		busy = false,
		onchanged,
		onaction
	}: {
		/** The token, as the hub lists it. */
		token: Token;
		/** Who looks at the list: what its own token holds. */
		onlooker: Onlooker;
		/** It gets push notifications. */
		pushOn?: boolean;
		/** Something is being saved: nothing more is started. */
		busy?: boolean;
		/** The token was renamed: the list is read again. */
		onchanged: () => void | Promise<void>;
		/**
		 * One of the token's dialogs is asked for.
		 *
		 * @param action - `list` reads what it may do; the others change it.
		 */
		onaction: (action: 'list' | Exclude<RowAction, 'rename'>) => void;
	} = $props();

	let editing = $state(false);
	let label = $state('');
	let field = $state<HTMLInputElement | null>(null);
	let saving = $state(false);
	let error = $state('');

	const status = $derived(tokenStatus(t, live.now));
	const named = $derived({ ...t, workspaces: live.wsNames(t.workspaces) });
	const sees = $derived(seesLabel(named, onlooker.who));
	const off = (action: RowAction) => offBecause(whyOff(action, t, onlooker));
	const tones = {
		works: 'text-muted-foreground',
		ending: 'border-warning/60 bg-warning/20',
		ended: 'border-critical/40 bg-critical/10 text-critical',
		unopened: ''
	};

	/** What holds the token: the browser by its name; for a key the
	 * program's own word for itself when it is no browser; nothing yet for
	 * a link nobody opened. */
	const holder = $derived.by(() => {
		if (status.state === 'unopened') return 'no device yet';
		const browser = deviceName(t.user_agent);
		if (t.kind !== 'key' || browser !== 'unknown device') return browser;
		return t.user_agent?.split(' ')[0] || 'A key';
	});

	$effect(() => {
		field?.select();
	});

	function edit() {
		label = t.label;
		error = '';
		editing = true;
	}

	/** Renames the token; the field stays open when that fails. */
	async function rename() {
		if (saving) return;
		const value = label.trim();
		if (!value || value === t.label) {
			editing = false;
			return;
		}
		saving = true;
		error = '';
		try {
			await relabelToken(t.id, value);
			await onchanged();
			editing = false;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			saving = false;
		}
	}
</script>

<div
	class="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5"
	data-testid="device"
	data-token={t.id}
>
	<div class="flex min-w-0 flex-1 basis-64 flex-col gap-0.5">
		<div class="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
			{#if editing}
				<form
					class="flex min-w-0 flex-1 flex-wrap items-center gap-1.5"
					onsubmit={(e) => {
						e.preventDefault();
						void rename();
					}}
				>
					<Input
						bind:ref={field}
						bind:value={label}
						class="h-7 max-w-56"
						aria-label="Name of {t.label}"
						maxlength={60}
						disabled={saving}
						onkeydown={(e) => {
							if (e.key === 'Escape') editing = false;
						}}
					/>
					<Button type="submit" size="xs" disabled={saving || !label.trim()} needs="devices:manage"
						>Save</Button
					>
					<Button type="button" variant="ghost" size="xs" onclick={() => (editing = false)}
						>Cancel</Button
					>
				</form>
			{:else}
				<span class="min-w-0 truncate font-medium">{t.label}</span>
				<Button
					variant="ghost"
					size="icon-xs"
					aria-label="Rename {t.label}"
					title="Rename"
					needs="devices:manage"
					onclick={edit}
					{...off('rename')}><PencilIcon /></Button
				>
			{/if}
			{#if t.current}
				<Badge variant="secondary">{t.kind === 'key' ? 'this key' : 'this device'}</Badge>
			{/if}
			{#if t.kind === 'key'}<Badge variant="outline" data-testid="device-kind">key</Badge>{/if}
			<button
				type="button"
				class={cn(
					badgeVariants({ variant: t.preset === 'owner' ? 'outline' : 'secondary' }),
					'cursor-pointer hover:bg-muted'
				)}
				aria-label="{grantLabel(t)}: see what {t.label} may do"
				title="See what it may do"
				data-testid="device-grant"
				onclick={() => onaction('list')}>{grantLabel(t).toLowerCase()}</button
			>
			{#if sees}
				<Badge variant="outline" title={seesTitle(named, onlooker.who)} data-testid="device-sees"
					>{sees}</Badge
				>
			{/if}
			<Badge
				variant="outline"
				class={tones[status.state]}
				data-testid="device-status"
				data-state={status.state}>{statusLabel(status)}</Badge
			>
		</div>
		<div class="text-xs text-muted-foreground">
			{holder} · added {fmtStamp(t.created_at)} ·
			{#if status.state === 'unopened' && t.expires_at}
				its link expires in {fmtDuration(t.expires_at - live.now)}
			{:else if t.last_seen_at}
				seen {fmtDuration(live.now - t.last_seen_at)} ago
			{:else}
				never seen
			{/if}
			{#if t.kind === 'key' && t.expires_at}
				{#if status.state === 'ended'}
					· ended {fmtDuration(live.now - t.expires_at)} ago; the hub keeps it a week from its end
				{:else if status.state === 'ending'}
					<!-- NOTE: the badge counts the days: here the moment, not a second count -->
					· ends {fmtStamp(t.expires_at)}
				{:else}
					· ends in {fmtDuration(t.expires_at - live.now)}
				{/if}
			{/if}
			{#if pushOn}· push on{/if}
		</div>
		{#if error}<p class="text-xs text-destructive" role="alert">{error}</p>{/if}
	</div>
	<div class="flex flex-wrap items-center gap-1.5">
		<Button
			variant="outline"
			size="xs"
			disabled={busy}
			needs="devices:manage"
			data-testid="device-regrant"
			onclick={() => onaction('grant')}
			{...off('grant')}>Change what it may do</Button
		>
		{#if t.kind === 'key'}
			<Button
				variant="outline"
				size="xs"
				disabled={busy}
				needs="devices:manage"
				data-testid="device-renew"
				onclick={() => onaction('renew')}
				{...off('renew')}>Renew</Button
			>
		{/if}
		<Button
			variant="outline"
			size="xs"
			disabled={busy}
			needs="devices:manage"
			data-testid="device-revoke"
			onclick={() => onaction('revoke')}
			{...off('revoke')}>Revoke</Button
		>
	</div>
</div>
