// What can be done with a workspace as a whole, for its heading on
// Projects and Workspaces and on its own page. Each asks in a dialog of its
// own (`workspaces/WorkspaceDialogs.svelte`).

import { goto } from '$app/navigation';
import ArchiveIcon from '@lucide/svelte/icons/archive';
import PencilIcon from '@lucide/svelte/icons/pencil';
import SettingsIcon from '@lucide/svelte/icons/settings';
import Trash2Icon from '@lucide/svelte/icons/trash-2';
import { live } from './live/store.svelte';
import type { Menu } from './menu';
import { copyLink, newTab } from './menu-links';
import { projectHref } from './notes';
import { workspaces } from './workspaces.svelte';

export function workspaceMenu(ws: string): Menu {
	const href = projectHref(ws);
	const why = workspaces.why;
	return {
		label: live.wsName(ws),
		href,
		groups: [
			[newTab(href)],
			[
				{
					id: 'rename',
					label: 'Rename…',
					icon: PencilIcon,
					why,
					run: () => workspaces.ask('rename', ws)
				},
				{
					id: 'settings',
					label: 'Settings',
					icon: SettingsIcon,
					run: () => goto(`${href}?tab=settings`)
				}
			],
			[copyLink(href)],
			[
				{
					id: 'archive',
					label: 'Archive…',
					icon: ArchiveIcon,
					why,
					run: () => workspaces.ask('archive', ws)
				},
				{
					id: 'delete',
					label: 'Delete…',
					icon: Trash2Icon,
					destructive: true,
					why,
					run: () => workspaces.ask('delete', ws)
				}
			]
		]
	};
}
