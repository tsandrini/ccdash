<script lang="ts">
	// What can be done with a workspace as a whole, behind the three dots
	// beside its name.
	import ArchiveIcon from '@lucide/svelte/icons/archive';
	import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import SettingsIcon from '@lucide/svelte/icons/settings';
	import Trash2Icon from '@lucide/svelte/icons/trash-2';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';
	import { workspaces } from '#lib/workspaces.svelte.js';

	let { ws }: { ws: string } = $props();
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger>
		{#snippet child({ props })}
			<Button variant="ghost" size="icon-xs" aria-label="More for {live.wsName(ws)}" {...props}>
				<EllipsisIcon />
			</Button>
		{/snippet}
	</DropdownMenu.Trigger>
	<DropdownMenu.Content align="end" class="w-44">
		<DropdownMenu.Item onSelect={() => workspaces.ask('rename', ws)} {...workspaces.off}>
			<PencilIcon /> Rename…
		</DropdownMenu.Item>
		<DropdownMenu.Item>
			{#snippet child({ props })}
				<a href="{projectHref(ws)}?tab=settings" {...props}><SettingsIcon /> Settings</a>
			{/snippet}
		</DropdownMenu.Item>
		<DropdownMenu.Separator />
		<DropdownMenu.Item onSelect={() => workspaces.ask('archive', ws)} {...workspaces.off}>
			<ArchiveIcon /> Archive…
		</DropdownMenu.Item>
		<DropdownMenu.Item
			variant="destructive"
			onSelect={() => workspaces.ask('delete', ws)}
			{...workspaces.off}
		>
			<Trash2Icon /> Delete…
		</DropdownMenu.Item>
	</DropdownMenu.Content>
</DropdownMenu.Root>
