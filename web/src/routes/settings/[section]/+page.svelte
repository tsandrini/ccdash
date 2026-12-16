<script lang="ts">
	// Settings in sections: Composer and Appearance (what is shared between
	// the devices, and what is this screen's), Notifications, Devices, and
	// Deployment (what the daemons' files say, shown only). A search over
	// all of them finds a setting by its name and leads to its row.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Highlight from '#lib/components/app/Highlight.svelte';
	import SearchBox from '#lib/components/data-table/SearchBox.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import Appearance from '#lib/components/settings/Appearance.svelte';
	import Composer from '#lib/components/settings/Composer.svelte';
	import Deployment from '#lib/components/settings/Deployment.svelte';
	import Devices from '#lib/components/settings/Devices.svelte';
	import Knowledge from '#lib/components/settings/Knowledge.svelte';
	import Notifications from '#lib/components/settings/Notifications.svelte';
	import Where from '#lib/components/settings/kit/Where.svelte';
	import { searchWords } from '#lib/match.js';
	import { findSettings, sectionLabel, type Found } from '#lib/settings-index.js';
	import { SECTIONS, sectionOf } from '#lib/settings.js';
	import { definitionOf, shared } from '#lib/settings.svelte.js';
	import { access } from '#lib/access.svelte.js';

	const views = {
		composer: Composer,
		appearance: Appearance,
		notifications: Notifications,
		knowledge: Knowledge,
		devices: Devices,
		deployment: Deployment
	};
	const section = $derived(sectionOf(page.params.section));
	const View = $derived(views[section]);

	let query = $state('');
	const words = $derived(searchWords(query));
	const found = $derived(findSettings(query));

	/** The settings this device had of its own that differ from the shared ones, by their names. */
	const differing = $derived(Object.keys(shared.differing).map((key) => definitionOf(key).label));

	function open(setting: Found) {
		query = '';
		goto(setting.href);
	}
</script>

<div class="mx-auto flex max-w-3xl flex-col gap-6 p-3 sm:p-4">
	<div class="flex flex-wrap items-center gap-x-3 gap-y-2">
		<nav class="-mx-3 min-w-0 overflow-x-auto px-3 sm:mx-0 sm:px-0" aria-label="Settings section">
			<div class="inline-flex w-fit gap-0.5 rounded-lg bg-muted p-[3px] text-sm whitespace-nowrap">
				{#each SECTIONS as [id, label] (id)}
					<a
						href="/settings/{id}"
						aria-current={id === section && !words.length ? 'page' : undefined}
						class="flex items-center gap-1.5 rounded-md px-2.5 py-1 {id === section && !words.length
							? 'bg-background font-medium text-foreground shadow-sm'
							: 'text-foreground/60 hover:text-foreground'}"
						onclick={() => (query = '')}
					>
						{label}
					</a>
				{/each}
			</div>
		</nav>
		<SearchBox bind:value={query} hint="Find a setting" class="ml-auto w-full sm:w-56" />
	</div>

	{#if access.me && !access.can('settings:read')}
		<p class="text-sm text-muted-foreground" role="status" data-testid="settings-unread">
			{access.who} may not read the shared settings (missing <code>settings:read</code>): they are
			shown as this device last had them, else at their defaults.
		</p>
	{:else if access.me && !access.can('settings:write')}
		<p class="text-sm text-muted-foreground" role="status" data-testid="settings-read-only">
			{access.who} may not change the shared settings (missing <code>settings:write</code>): their
			rows are read-only. What is kept on this device can still be changed.
		</p>
	{/if}

	{#if differing.length}
		<div
			class="flex flex-col gap-2 rounded-lg border border-warning/50 bg-warning/10 p-3 text-sm"
			role="status"
			data-testid="settings-differing"
		>
			<p>
				These settings are shared between your devices now, and this device had its own:
				<span class="font-medium">{differing.join(', ')}</span>. The shared ones are in use.
			</p>
			<div class="flex flex-wrap gap-2">
				<Button size="sm" variant="outline" needs="settings:write" onclick={() => shared.useOwn()}
					>Use this device's everywhere</Button
				>
				<Button size="sm" variant="ghost" onclick={() => shared.keepShared()}
					>Keep the shared ones</Button
				>
			</div>
		</div>
	{/if}

	{#if words.length}
		<section class="flex flex-col gap-1.5" data-testid="settings-found">
			<h2 class="text-base font-semibold">
				{found.length ? `${found.length} found` : 'Nothing found'}
			</h2>
			{#if found.length}
				<ul class="divide-y rounded-lg border px-3">
					{#each found as setting (setting.id)}
						<li>
							<a
								class="-mx-3 flex flex-col gap-0.5 px-3 py-2.5 hover:bg-accent/40"
								href={setting.href}
								onclick={(e) => {
									e.preventDefault();
									open(setting);
								}}
							>
								<span class="flex flex-wrap items-center gap-x-2 gap-y-0.5">
									<span class="text-sm font-medium"><Highlight text={setting.label} {words} /></span
									>
									<Where where={setting.where} />
									<span class="ml-auto text-xs text-muted-foreground"
										>{sectionLabel(setting.section)}</span
									>
								</span>
								{#if setting.help}
									<span class="text-sm text-muted-foreground"
										><Highlight text={setting.help} {words} /></span
									>
								{/if}
							</a>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="text-sm text-muted-foreground">
					No setting has those words. What a session's page, a project or the workspace sync can be
					set to is on their own pages.
				</p>
			{/if}
		</section>
	{:else}
		<View />
	{/if}
</div>
