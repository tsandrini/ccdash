<script lang="ts">
	// Settings › Composer: how the field behaves (vim keys, line numbers,
	// markdown, wrapping), the vimrc, the quick replies, the templates and
	// how photos are attached. These are shared: the same on every device.
	// Which machine puts a recording into words and which one opens the
	// editor are this device's.
	import { Button } from '#lib/components/ui/button/index.js';
	import { editHostFor } from '#lib/drafts.js';
	import { live } from '#lib/live/store.svelte.js';
	import { prefs, type Template } from '#lib/prefs.svelte.js';
	import { definitionOf, shared } from '#lib/settings.svelte.js';
	import { bridgeWatch } from '#lib/vim.js';
	import SettingRow from './kit/SettingRow.svelte';
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';
	import TextControl from './kit/TextControl.svelte';
	import TemplatesControl from './TemplatesControl.svelte';

	/** What a saved vimrc's lines came to: the ones not taken, none when all were. */
	let vimrcErrors = $state<string[] | null>(null);
	/** Machines that put recordings into words. */
	const transcribers = $derived(live.hosts.filter((h) => h.features.transcribe));
	/** Machines whose collector opens an editor from the panel. */
	const editors = $derived(live.hosts.filter((h) => h.features.edit));
	/** Where Ctrl G would open the editor from this device right now. */
	const opensOn = $derived(editHostFor(null));
	const firefox = /firefox/i.test(navigator.userAgent);
	let helper = $state(false);
	$effect(() => bridgeWatch((present) => (helper = present)));

	const vimrc = $derived(definitionOf('composer.vimrc'));
	/** The settings this device had of its own that differ from the shared ones, by their names. */
	const differing = $derived(Object.keys(shared.differing).map((key) => definitionOf(key).label));

	const selectClass =
		'h-8 w-full rounded-lg border border-input bg-transparent px-2 text-sm dark:bg-input/30';

	async function saveVimrc(text: string) {
		const { checkVimrc } = await import('#lib/vim.js');
		vimrcErrors = checkVimrc(text);
		await shared.set('composer.vimrc', text);
	}
</script>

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
			<Button size="sm" variant="outline" onclick={() => shared.useOwn()}
				>Use this device's everywhere</Button
			>
			<Button size="sm" variant="ghost" onclick={() => shared.keepShared()}
				>Keep the shared ones</Button
			>
		</div>
	</div>
{/if}

<SettingsGroup title="The field" where="shared">
	{#snippet description()}
		Enter is a new line; Ctrl Enter sends. The field keeps its draft on the hub, so a prompt begun
		on the phone is on the desktop.
	{/snippet}
	<SharedSetting key="composer.vim" />
	<SharedSetting key="composer.numbers" />
	<SharedSetting key="composer.markdown" />
	<SharedSetting key="composer.wrap" />
</SettingsGroup>

<SettingsGroup title="With vim keys" where="shared">
	<SharedSetting key="composer.clipboard" />
	<SharedSetting key="composer.paste">
		{#snippet note()}
			Chromium asks once. Firefox puts a small Paste button under the cursor whenever the text came
			from another program, unless the
			<span class="font-medium text-foreground">ccdash clipboard</span> helper extension is
			installed (<code class="font-mono">firefox-ext/</code> in the repository).
			{#if helper}
				<span class="text-your-turn">The helper is on this page.</span>
			{:else if firefox}
				<span class="text-warning">The helper is not on this page.</span>
			{/if}
			Ctrl Shift V and Shift Insert never ask, in either browser.
		{/snippet}
	</SharedSetting>
	<SharedSetting key="composer.hop" />
	<SharedSetting key="composer.hop_keys" disabled={!prefs.editor.hop} />
	<SharedSetting key="composer.vimrc">
		{#snippet note()}
			<code class="font-mono">:w</code> keeps the draft at once,
			<code class="font-mono">:x</code> is done editing.
		{/snippet}
		{#if vimrc.kind.type === 'text'}
			<TextControl
				value={prefs.vimrc}
				label={vimrc.label}
				max={vimrc.kind.max}
				code
				onchange={saveVimrc}
			>
				{#snippet after()}
					{#if vimrcErrors !== null}
						<span class="text-xs {vimrcErrors.length ? 'text-warning' : 'text-muted-foreground'}">
							{vimrcErrors.length
								? `Not taken: ${vimrcErrors.join('; ')}`
								: 'Saved; every line taken.'}
						</span>
					{/if}
				{/snippet}
			</TextControl>
		{/if}
	</SharedSetting>
</SettingsGroup>

<SettingsGroup title="Quick replies and templates" where="shared">
	<SharedSetting key="composer.quick_replies" />
	<SharedSetting key="composer.templates">
		<TemplatesControl
			value={prefs.templates}
			onchange={(list: Template[]) => shared.set('composer.templates', list)}
		/>
	</SharedSetting>
</SettingsGroup>

<SettingsGroup title="Attachments" where="shared">
	{#if live.hub?.features.attachments}
		<SharedSetting key="attachments.resize">
			{#snippet note()}
				Claude scales a picture down to this anyway. A smaller photo also leaves out its place and
				device data. Off, photos go as they are (the + menu's "Photos in full size" is the same
				switch): for fine print Claude should crop itself. What the hub keeps and for how long is in
				<a class="underline" href="/files">Files</a>.
			{/snippet}
		</SharedSetting>
		<SharedSetting key="attachments.edge" disabled={!prefs.attach.resize} />
	{:else}
		<p class="py-3 text-sm text-muted-foreground">
			Attachments are off on this hub (<code class="font-mono">[attachments] enable</code>).
		</p>
	{/if}
</SettingsGroup>

<SettingsGroup title="This device's machines" where="device">
	<SettingRow
		id="device.dictation_host"
		label="Dictation is put into words on"
		help="The microphone in a message field records; a machine makes words of the recording, which land in the field for you to read over and send. The recording is not kept."
	>
		{#if transcribers.length}
			<select
				class={selectClass}
				aria-label="Dictation is put into words on"
				value={prefs.dictationHost}
				onchange={(e) => prefs.setDictationHost(e.currentTarget.value)}
			>
				<option value="">Auto: the session's machine, else any that can</option>
				{#each transcribers as h (h.name)}
					<option value={h.name}>{live.hostLabel(h.name)}</option>
				{/each}
			</select>
		{:else}
			<span class="text-sm text-muted-foreground">No machine does yet</span>
		{/if}
		{#snippet note()}
			{#if !transcribers.length}
				Set <code class="font-mono">services.ccdash.transcribe.enable</code> on one (or
				<code class="font-mono">[transcribe] command</code> in its collector's configuration).
			{/if}
		{/snippet}
	</SettingRow>
	<SettingRow
		id="device.edit_host"
		label="Edit in an editor opens on"
		help="Ctrl G opens the draft in an editor on a machine, through its collector. Auto is the machine this device sits at, else the session's own, else the first that can."
	>
		{#if editors.length}
			<select
				class={selectClass}
				aria-label="Edit in an editor opens on"
				value={prefs.editHost}
				onchange={(e) => prefs.setEditHost(e.currentTarget.value)}
			>
				<option value="">Auto</option>
				{#each editors as h (h.name)}
					<option value={h.name}>{h.name}{h.connected ? '' : ' (offline)'}</option>
				{/each}
			</select>
		{:else}
			<span class="text-sm text-muted-foreground">No machine does yet</span>
		{/if}
		{#snippet note()}
			{#if live.here}
				This device looks to be on <span class="font-medium text-foreground">{live.here}</span>.
			{:else}
				No machine's collector connects from this device's address: pick one, or the editor opens on
				the session's machine.
			{/if}
			{#if opensOn}
				Right now Ctrl G would open on
				<span class="font-medium text-foreground">{opensOn}</span>.
			{/if}
			{#if !editors.length}
				A machine's collector needs <code class="font-mono">[edit] command</code> (Home Manager:
				<code class="font-mono">services.ccdash.terminal</code> and
				<code class="font-mono">editor</code>).
			{/if}
		{/snippet}
	</SettingRow>
</SettingsGroup>
