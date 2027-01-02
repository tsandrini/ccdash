<script lang="ts">
	// Settings › Appearance: how the panel looks on this device (theme,
	// colours, size, whether code wraps), and what looks the same on every
	// device (the background of the pages, how the graph is drawn).
	import { Button } from '#lib/components/ui/button/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { layout, PRESETS } from '#lib/layout.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { prefs, TEXT_SIZES, type Motion, type Theme } from '#lib/prefs.svelte.js';
	import { paletteSwatch, SCHEMES, swatch, WALLPAPER } from '#lib/theme.js';
	import { shared } from '#lib/settings.svelte.js';
	import BackgroundPicker from './BackgroundPicker.svelte';
	import DeviceRow from './kit/DeviceRow.svelte';
	import SettingsGroup from './kit/SettingsGroup.svelte';
	import SharedSetting from './kit/SharedSetting.svelte';

	const THEMES: [Theme, string][] = [
		['auto', 'System'],
		['light', 'Light'],
		['dark', 'Dark']
	];
	const MOTIONS: [Motion, string][] = [
		['normal', 'Normal'],
		['reduced', 'Reduced'],
		['none', 'None']
	];
	const reporting = $derived(live.hosts.filter((h) => h.palette));
	const wallpaper = $derived(
		[prefs.followed?.host, prefs.followed?.palette.wallpaper].filter(Boolean).join(' · ')
	);
	const modes = (s: (typeof SCHEMES)[number]) =>
		s.css || (s.dark && s.light) ? 'Light and dark' : s.dark ? 'Dark only' : 'Light only';
	const autoLabel = $derived(
		TEXT_SIZES.find((s) => s.value === prefs.autoTextSize)?.label.toLowerCase() ?? 'normal'
	);

	/** No pattern: how strong it is and where says nothing. */
	const plain = $derived(shared.get<string>('appearance.background') === 'none');
</script>

{#snippet choice(id: string, name: string, sub: string, colours: string[])}
	<button
		type="button"
		class="flex min-w-0 flex-col gap-1.5 rounded-lg border bg-card p-2 text-left transition-colors hover:bg-accent/40 {prefs.scheme ===
		id
			? 'border-primary ring-1 ring-primary'
			: ''}"
		aria-pressed={prefs.scheme === id}
		onclick={() => prefs.setScheme(id)}
	>
		<span class="flex h-6 overflow-hidden rounded border" aria-hidden="true">
			{#each colours as colour, i (i)}<i class="flex-1" style:background={colour}></i>{/each}
		</span>
		<span class="truncate text-sm font-medium">{name}</span>
		<span class="truncate text-xs text-muted-foreground">{sub}</span>
	</button>
{/snippet}

<SettingsGroup id="appearance-theme" title="Theme and text" where="device">
	<DeviceRow key="device.theme">
		<div class="flex flex-wrap gap-1.5 sm:justify-end" role="group" aria-label="Theme">
			{#each THEMES as [theme, name] (theme)}
				<Button
					variant={prefs.theme === theme ? 'default' : 'outline'}
					size="sm"
					aria-pressed={prefs.theme === theme}
					onclick={() => prefs.setTheme(theme)}>{name}</Button
				>
			{/each}
		</div>
	</DeviceRow>
	<DeviceRow key="device.scheme" wide>
		{#snippet note()}
			The wallpaper's colours come from DankMaterialShell, else from pywal's
			<code class="font-mono">wal/colors.json</code>. pywal's palette has one mode, so it decides
			light or dark.
		{/snippet}
		<div class="flex flex-col gap-2">
			<div class="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-4">
				{@render choice(
					WALLPAPER,
					'Wallpaper',
					wallpaper || 'No machine has reported one',
					prefs.followed ? paletteSwatch(prefs.followed.palette) : []
				)}
				{#each SCHEMES as s (s.id)}
					{@render choice(s.id, s.label, modes(s), swatch(s))}
				{/each}
			</div>
			{#if reporting.length > 1}
				<div class="flex flex-wrap items-center gap-1.5">
					<span class="text-xs text-muted-foreground">The wallpaper of</span>
					{#each reporting as h (h.name)}
						<Button
							variant={prefs.followed?.host === h.name ? 'default' : 'outline'}
							size="xs"
							aria-pressed={prefs.followed?.host === h.name}
							onclick={() => prefs.setWallHost(h.name, live.hosts)}>{h.name}</Button
						>
					{/each}
				</div>
			{/if}
		</div>
	</DeviceRow>
	<DeviceRow key="device.text_size" wide>
		{#snippet note()}
			Auto is Small on a phone and Normal on a tablet or a computer. Now {prefs.textScale}% of the
			browser's text size: a zoom set in the browser or in the installed app still applies on top of
			it.
		{/snippet}
		<div class="flex flex-wrap gap-1.5" role="group" aria-label="Size">
			<Button
				variant={prefs.textSize === 'auto' ? 'default' : 'outline'}
				size="sm"
				aria-pressed={prefs.textSize === 'auto'}
				onclick={() => prefs.setTextSize('auto')}>Auto ({autoLabel})</Button
			>
			{#each TEXT_SIZES as size (size.value)}
				<Button
					variant={prefs.textSize === size.value ? 'default' : 'outline'}
					size="sm"
					aria-pressed={prefs.textSize === size.value}
					onclick={() => prefs.setTextSize(size.value)}>{size.label}</Button
				>
			{/each}
		</div>
	</DeviceRow>
	<DeviceRow key="device.layout" wide>
		<div class="flex flex-wrap gap-1.5" role="group" aria-label="Layout of a session">
			{#each [...PRESETS, ...layout.mine] as p (p.name)}
				<Button
					variant={layout.preset?.name === p.name ? 'default' : 'outline'}
					size="sm"
					aria-pressed={layout.preset?.name === p.name}
					title={p.about || undefined}
					onclick={() => layout.set(p.layout)}>{p.name}</Button
				>
			{/each}
			{#if !layout.preset}
				<span class="self-center text-xs text-muted-foreground">Now a mix of your own</span>
			{/if}
		</div>
	</DeviceRow>
	<DeviceRow key="device.motion">
		<div class="flex flex-wrap gap-1.5 sm:justify-end" role="group" aria-label="Animations">
			{#each MOTIONS as [level, name] (level)}
				<Button
					variant={prefs.motion === level ? 'default' : 'outline'}
					size="sm"
					aria-pressed={prefs.motion === level}
					onclick={() => prefs.setMotion(level)}>{name}</Button
				>
			{/each}
		</div>
	</DeviceRow>
	<DeviceRow key="device.code_wrap" small>
		<Switch
			checked={prefs.codeWrap}
			aria-label="Wrap long lines in code blocks and diffs"
			onCheckedChange={(on) => prefs.setCodeWrap(on)}
			data-testid="code-wrap-setting"
		/>
	</DeviceRow>
</SettingsGroup>

<SettingsGroup id="appearance-background" title="Background" where="shared">
	<SharedSetting key="appearance.background" wide><BackgroundPicker /></SharedSetting>
	<SharedSetting key="appearance.background_strength" disabled={plain} />
	<SharedSetting key="appearance.background_pages" disabled={plain} />
</SettingsGroup>

<SettingsGroup id="appearance-graph" title="Knowledge graph" where="shared">
	{#snippet description()}
		How a project's graph is drawn. The same choices are on the graph itself, under Display, with
		its physics.
	{/snippet}
	<SharedSetting key="graph.view" />
	<SharedSetting key="graph.colour" wide />
	<SharedSetting key="graph.size" />
	<SharedSetting key="graph.layout" />
</SettingsGroup>
