<script lang="ts">
	// What is done most with a project, there when the pointer is on it: a
	// session in it, an issue, the pin, the rest under "…".
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import PinIcon from '@lucide/svelte/icons/pin';
	import PinOffIcon from '@lucide/svelte/icons/pin-off';
	import PlayIcon from '@lucide/svelte/icons/play';
	import { goto } from '$app/navigation';
	import MoreButton from '#lib/components/app/MoreButton.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { noHost } from '#lib/issue-menu.js';
	import type { Menu } from '#lib/menu.js';
	import { newNoteHref } from '#lib/notes.js';
	import { shelf } from '#lib/shelf.svelte.js';
	import { starter } from '#lib/starter.svelte.js';
	import type { Standing } from './standing.js';

	let { s, name, menu }: { s: Standing; name: string; menu: () => Menu | null } = $props();
	const pinned = $derived(shelf.pins.includes(s.key));
</script>

<span class="flex items-center gap-0.5" data-still>
	<Button
		variant="ghost"
		size="icon-xs"
		needs="sessions:launch"
		disabled={Boolean(noHost())}
		aria-label="Start a session in {name}"
		title={noHost() ?? 'Start a session here'}
		onclick={() => starter.show({ ws: s.ws, project: s.project })}><PlayIcon /></Button
	>
	<Button
		variant="ghost"
		size="icon-xs"
		needs="notes:write"
		aria-label="New issue in {name}"
		title="New issue"
		onclick={() => goto(newNoteHref(s.ws, 'issue', s.project))}><CircleDotIcon /></Button
	>
	<Button
		variant="ghost"
		size="icon-xs"
		needs="settings:write"
		aria-label="{pinned ? 'Unpin' : 'Pin'} {name}"
		title={pinned ? 'Unpin' : 'Pin to the top'}
		onclick={() => (pinned ? shelf.unpin(s.key) : shelf.pin(s.key))}
		>{#if pinned}<PinOffIcon />{:else}<PinIcon />{/if}</Button
	>
	<MoreButton label="Actions for {name}" {menu} />
</span>
