<script lang="ts">
	// Settings › Deployment: what runs where, as the hub's and the
	// machines' configuration files say. Shown here, changed there (the
	// NixOS and Home Manager modules, with a rebuild): what the hub does
	// and keeps, and what each machine's collector does.
	import CheckIcon from '@lucide/svelte/icons/check';
	import MinusIcon from '@lucide/svelte/icons/minus';
	import type { HostFeatures } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { fmtBytes, fmtDuration, fmtFullDate, fmtStamp } from '#lib/format.js';
	import { kept } from '#lib/kept.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import SettingRow from './kit/SettingRow.svelte';
	import SettingsGroup from './kit/SettingsGroup.svelte';

	const PARTS: [string, string, string][] = [
		['texts', 'Texts', 'Prompts, replies, tool output: what a conversation shows'],
		['numbers', 'Numbers', 'What History and Analytics sum up, without the texts'],
		['knowledge', 'Knowledge', 'Memories, issues, progress, documents'],
		['sync', 'Sync', 'What the state and workspace syncs remember'],
		['other', 'Other', 'Devices, drafts, attachments and the rest']
	];
	/** What a machine's collector does, with the key that turns it on. */
	const DOES: [keyof HostFeatures, string, string][] = [
		['launch', 'Starts sessions', '[launch] command'],
		['channel', 'Takes replies', '[launch] channel'],
		['attach', 'Opens a terminal', '[attach] command'],
		['edit', 'Opens an editor', '[edit] command'],
		['terminal', 'Keeps shells', '[shells] enable'],
		['worktrees', 'Reports worktrees', '[worktrees] enable'],
		['sync', 'Syncs Claude state', '[sync] enable'],
		['workspace', 'Syncs the workspace', '[workspace] enable'],
		['attachments', 'Fetches attachments', '[attachments] enable'],
		['transcribe', 'Dictation', '[transcribe] command']
	];

	$effect(() => {
		if (live.ready) kept.want();
	});

	const k = $derived(kept.value);
	const parts = $derived(
		k?.tables
			? PARTS.map(([id, label, what]) => ({
					id,
					label,
					what,
					bytes: k.tables!.filter((t) => t.part === id).reduce((n, t) => n + t.bytes, 0),
					tables: k.tables!.filter((t) => t.part === id && t.bytes > 0)
				})).filter((p) => p.bytes > 0)
			: []
	);
	const age = (days: number) => (days ? `${days} days` : 'For good');
	const features = $derived(live.hub?.features);
</script>

{#snippet onOff(on: boolean | undefined)}
	<span class="text-sm {on ? '' : 'text-muted-foreground'}">{on ? 'On' : 'Off'}</span>
{/snippet}

<p class="text-sm text-muted-foreground">
	Where things run and what they can do is set in the hub's and each machine's configuration file,
	through the NixOS and Home Manager modules, with a rebuild. It is shown here and changed there.
	What you change in the panel is in the other sections.
</p>

<SettingsGroup title="The hub" where="file">
	<SettingRow id="deployment.hub" label="Name" small>
		<span class="text-sm">{live.host || '…'}</span>
	</SettingRow>
	<SettingRow
		id="deployment.workspace"
		label="Workspace sync"
		help="The workspace root travels between the machines through the hub. What travels is set under Workspace › Configuration."
		small
	>
		{#snippet note()}<code class="font-mono">workspace.enable</code>{/snippet}
		{@render onOff(features?.workspace)}
	</SettingRow>
	<SettingRow
		id="deployment.worktree_sync"
		label="Worktrees travel"
		help="The worktrees of sessions travel with the workspace."
		small
	>
		{#snippet note()}<code class="font-mono">worktrees.sync</code>{/snippet}
		{@render onOff(features?.worktree_sync)}
	</SettingRow>
	<SettingRow
		id="deployment.attachments"
		label="Attachments"
		help="Photos and files go with a prompt."
		small
	>
		{#snippet note()}<code class="font-mono">attachments.enable</code>{/snippet}
		{@render onOff(features?.attachments)}
	</SettingRow>
</SettingsGroup>

<SettingsGroup title="What the hub keeps" where="file">
	{#snippet description()}
		Nothing is deleted by age unless the configuration sets one.
	{/snippet}
	<div data-testid="settings-history">
		{#if kept.failed}
			<p class="py-3 text-sm text-destructive" role="alert">{kept.failed}</p>
		{:else if !k}
			<p class="py-3 text-sm text-muted-foreground">Loading…</p>
		{:else}
			<div class="divide-y">
				<SettingRow
					id="deployment.retention"
					label="History is kept"
					help="Everything a session leaves: its events, numbers and texts."
					small
				>
					{#snippet note()}<code class="font-mono">store.retention_days</code>{/snippet}
					<span class="text-sm">{age(k.retention_days)}</span>
				</SettingRow>
				<SettingRow
					id="deployment.text_days"
					label="The texts are kept"
					help="Prompts, replies and tool output. Past this age a session keeps its numbers for History and Analytics."
					small
				>
					{#snippet note()}<code class="font-mono">store.text_days</code>{/snippet}
					<span class="text-sm">
						{k.text_days && (!k.retention_days || k.text_days < k.retention_days)
							? `${k.text_days} days`
							: age(k.retention_days)}
					</span>
				</SettingRow>
				<SettingRow id="deployment.since" label="It holds" small>
					<span class="text-right text-sm">
						{k.sessions.toLocaleString()} sessions, {k.events.toLocaleString()} events
						<span class="block text-xs text-muted-foreground">
							{#if k.since}
								since {fmtFullDate(k.since)}, {fmtDuration(live.now - k.since)} ago
							{:else}
								nothing recorded yet
							{/if}
							{#if k.texts_since}· texts since {fmtFullDate(k.texts_since)}{/if}
						</span>
					</span>
				</SettingRow>
				<SettingRow id="deployment.size" label="The database" wide>
					<div class="flex flex-col gap-2">
						<span class="text-sm">{fmtBytes(k.bytes)}</span>
						{#if parts.length}
							<ul class="flex flex-col gap-1.5 text-sm" data-testid="history-parts">
								{#each parts as p (p.id)}
									<li class="flex flex-col">
										<span class="flex flex-wrap items-baseline gap-x-2">
											<span class="font-medium">{p.label}</span>
											<span class="tabular-nums">{fmtBytes(p.bytes)}</span>
											<span class="text-xs text-muted-foreground">{p.what}</span>
										</span>
										<span class="text-xs text-muted-foreground">
											{p.tables
												.slice(0, 6)
												.map((t) => `${t.name} ${fmtBytes(t.bytes)}`)
												.join(' · ')}
										</span>
									</li>
								{/each}
							</ul>
						{/if}
						<span class="flex flex-wrap items-center gap-2">
							<Button
								variant="outline"
								size="sm"
								disabled={kept.loading}
								data-testid="history-measure"
								onclick={() => kept.load(true)}
							>
								{kept.loading
									? 'Measuring…'
									: k.tables
										? 'Measure again'
										: 'Measure where the space goes'}
							</Button>
							<span class="text-xs text-muted-foreground">
								{k.measured_at
									? `Measured ${fmtStamp(k.measured_at)}`
									: 'Measuring reads the whole database once.'}
							</span>
						</span>
					</div>
				</SettingRow>
			</div>
		{/if}
	</div>
</SettingsGroup>

<SettingsGroup title="The machines" where="file">
	{#snippet description()}
		What each machine's collector does. Uptime, load, power and wake are on the
		<a href="/machines" class="underline underline-offset-2">Machines</a> page; each machine's copy
		of the Claude Code state on <a href="/state" class="underline underline-offset-2">State</a>.
	{/snippet}
	{#each live.hosts as h (h.name)}
		<div class="flex flex-col gap-2 py-3" data-testid="deployment-machine">
			<div class="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
				<i
					class="inline-block size-2 shrink-0 rounded-full {h.connected
						? 'bg-your-turn'
						: 'bg-critical'}"
					aria-hidden="true"
				></i>
				<a class="font-medium hover:underline" href="/machines/{h.name}">{h.name}</a>
				<span class="text-muted-foreground">
					{h.connected ? 'connected' : 'offline'} for {fmtDuration(live.now - h.since)}
					{#if live.here === h.name}· this device is here{/if}
				</span>
			</div>
			<ul class="grid grid-cols-2 gap-x-4 gap-y-1 text-sm sm:grid-cols-3">
				{#each DOES as [feature, name, key] (feature)}
					<li
						class="flex items-center gap-1.5 {h.features[feature] ? '' : 'text-muted-foreground'}"
						title={key}
					>
						{#if h.features[feature]}
							<CheckIcon class="size-3.5 shrink-0 text-your-turn" aria-label="on" />
						{:else}
							<MinusIcon class="size-3.5 shrink-0" aria-label="off" />
						{/if}
						{name}
					</li>
				{/each}
			</ul>
		</div>
	{:else}
		<p class="py-3 text-sm text-muted-foreground">No collector has reported yet.</p>
	{/each}
</SettingsGroup>
