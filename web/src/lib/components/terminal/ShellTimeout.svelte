<script lang="ts">
	// How long one shell may sit idle before it is ended
	// (`lib/shell-menu.svelte.ts`): as the shared setting says, a time of
	// its own, or for good.
	import { untrack } from 'svelte';
	import { Unauthorized } from '#lib/api/client.js';
	import { setTerminalTimeout } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { shared } from '#lib/settings.svelte.js';
	import { IDLE_HOURS, inUnit, timeoutWords, toMins, UNITS, type Unit } from '#lib/shell-idle.js';
	import { timer } from '#lib/shell-menu.svelte.js';

	const shell = $derived(timer.shell);
	const everywhere = $derived(shared.get<number>(IDLE_HOURS) * 60);

	let pick = $state<'shared' | 'own' | 'never'>('shared');
	let n = $state('');
	let unit = $state<Unit>('hours');
	let form = $state<HTMLFormElement | null>(null);
	let busy = $state(false);
	let error = $state('');

	// NOTE: as the shell was when the form opened: a later report does not undo what is typed
	$effect(() => {
		if (!shell) return;
		const own = shell.kept?.timeout_mins ?? null;
		pick = own === null ? 'shared' : own === 0 ? 'never' : 'own';
		const shown = inUnit(own || untrack(() => everywhere) || 24 * 60);
		n = String(shown.n);
		unit = shown.unit;
		error = '';
	});

	const own = $derived(toMins(Number(n), unit));
	const usable = $derived(pick !== 'own' || own !== null);

	async function save() {
		if (!shell?.id || !usable || busy) return;
		busy = true;
		error = '';
		try {
			const mins = pick === 'shared' ? null : pick === 'never' ? 0 : own;
			await setTerminalTimeout(shell.id, shell.host, mins);
			timer.open = false;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

{#snippet choice(value: typeof pick, label: string)}
	<label class="flex h-8 cursor-pointer items-center gap-2 text-sm">
		<input type="radio" name="shell-timeout" class="accent-primary" {value} bind:group={pick} />
		{label}
	</label>
{/snippet}

<Dialog.Root bind:open={timer.open}>
	<!-- NOTE: the form opens on what is set, not in the number, where a phone would show its keyboard -->
	<Dialog.Content
		data-testid="shell-timeout"
		onOpenAutoFocus={(e) => {
			e.preventDefault();
			form?.querySelector<HTMLInputElement>('input:checked')?.focus();
		}}
	>
		{#if shell}
			<Dialog.Header>
				<Dialog.Title>Idle timeout of “{shell.name}”</Dialog.Title>
				<Dialog.Description>
					It is ended once it has sat at its prompt for this long. The time does not run while a
					command does, and starts anew with everything typed or printed in it.
				</Dialog.Description>
			</Dialog.Header>
			<form
				bind:this={form}
				class="flex flex-col gap-3"
				onsubmit={(e) => {
					e.preventDefault();
					void save();
				}}
			>
				<div class="flex flex-col gap-1" role="radiogroup" aria-label="Idle timeout">
					{@render choice('shared', `As for every shell (${timeoutWords(everywhere)})`)}
					<div class="flex flex-wrap items-center gap-2">
						{@render choice('own', 'After')}
						<Input
							type="number"
							min="1"
							step="any"
							inputmode="numeric"
							bind:value={n}
							class="h-8 w-20 text-right tabular-nums"
							aria-label="Idle time"
							aria-invalid={!usable}
							onpointerdown={() => (pick = 'own')}
							oninput={() => (pick = 'own')}
						/>
						<SmartSelect
							bind:value={unit}
							options={UNITS.map((u) => ({ value: u.id, label: u.id }))}
							label="Unit of the idle time"
							class="h-8 w-28 text-sm"
							onchange={() => (pick = 'own')}
						/>
					</div>
					{@render choice('never', 'Never')}
				</div>
				{#if !usable}
					<p class="text-sm text-muted-foreground">Between a minute and a year.</p>
				{/if}
				{#if error}<p class="text-sm text-critical" role="alert">{error}</p>{/if}
				<Dialog.Footer>
					<Button variant="outline" type="button" onclick={() => (timer.open = false)}
						>Cancel</Button
					>
					<Button type="submit" disabled={busy || !usable} needs="shells:use">Save</Button>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>
