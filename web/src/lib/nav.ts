// The registry of areas: what each is called, which pages are its, the
// permission that reads it. Adding an area is one entry here, its route
// folder and its place in the rail or in a view (`nav-views.ts`). An area
// whose feature is off everywhere stays out of the shell and the palette
// (its route still answers). An area names the permission its page reads
// with (`needs`): a token without it is told so in one line where the page
// would be (the shell, `routes/+layout.svelte`).

import type { Component } from 'svelte';
import ActivityIcon from '@lucide/svelte/icons/activity';
import BarChart3Icon from '@lucide/svelte/icons/bar-chart-3';
import ComputerIcon from '@lucide/svelte/icons/computer';
import FileChartColumnIcon from '@lucide/svelte/icons/file-chart-column';
import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
import FolderKanbanIcon from '@lucide/svelte/icons/folder-kanban';
import FolderSyncIcon from '@lucide/svelte/icons/folder-sync';
import FilesIcon from '@lucide/svelte/icons/files';
import FoldersIcon from '@lucide/svelte/icons/folders';
import HardDriveIcon from '@lucide/svelte/icons/hard-drive';
import HistoryIcon from '@lucide/svelte/icons/history';
import ListIcon from '@lucide/svelte/icons/list';
import ScrollTextIcon from '@lucide/svelte/icons/scroll-text';
import SettingsIcon from '@lucide/svelte/icons/settings';
import SquareTerminalIcon from '@lucide/svelte/icons/square-terminal';
import type { Permission, Session } from './api/types';
import { live } from './live/store.svelte';
import { shown } from './session';

export type Area = {
	href: string;
	label: string;
	icon: Component;
	/** Whether a path belongs to the area. */
	match: (path: string) => boolean;
	/** A count shown next to the entry. */
	badge?: (sessions: Session[]) => number;
	/** Whether the area is offered at all; always without. */
	on?: () => boolean;
	/** The permission its pages read with; without one any token reads them. */
	needs?: Permission;
	/** The hub's protocol the area came with: a dev server's hub may be older. */
	since?: number;
};

const under = (prefix: string) => (path: string) =>
	path === prefix || path.startsWith(`${prefix}/`);

export const areas: Area[] = [
	{
		href: '/',
		needs: 'sessions:read',
		label: 'Now',
		icon: ActivityIcon,
		match: (path) => path === '/',
		badge: (sessions) =>
			sessions.filter((s) => s.activity === 'permission' || shown(s) === 'your_turn').length
	},
	{
		href: '/sessions',
		needs: 'sessions:read',
		label: 'Sessions',
		icon: ListIcon,
		match: under('/sessions')
	},
	{
		href: '/projects',
		needs: 'notes:read',
		label: 'Projects',
		icon: FolderKanbanIcon,
		match: (path) => under('/projects')(path) || under('/notes')(path)
	},
	{
		href: '/worktrees',
		needs: 'worktrees:read',
		label: 'Worktrees',
		icon: FolderGitIcon,
		match: under('/worktrees'),
		on: () => live.anyHost('worktrees')
	},
	{
		href: '/terminals',
		needs: 'shells:read',
		label: 'Terminals',
		icon: SquareTerminalIcon,
		match: under('/terminals'),
		on: () => live.anyHost('terminal')
	},
	{
		href: '/reports',
		needs: 'notes:read',
		label: 'Reports',
		icon: FileChartColumnIcon,
		match: under('/reports')
	},
	{
		href: '/files',
		needs: 'attachments:read',
		label: 'Files',
		icon: FilesIcon,
		match: under('/files'),
		on: () => Boolean(live.hub?.features.attachments)
	},
	{
		href: '/history',
		needs: 'sessions:read',
		label: 'History',
		icon: HistoryIcon,
		match: under('/history')
	},
	{
		href: '/analytics/overview',
		needs: 'analytics:read',
		label: 'Analytics',
		icon: BarChart3Icon,
		match: under('/analytics')
	},
	{
		href: '/machines',
		needs: 'sessions:read',
		label: 'Machines',
		icon: ComputerIcon,
		match: under('/machines')
	},
	{
		href: '/workspaces',
		needs: 'workspaces:manage',
		since: 38,
		label: 'Workspaces',
		icon: FoldersIcon,
		match: under('/workspaces')
	},
	{
		href: '/harness',
		needs: 'harness:read',
		label: 'Harness',
		icon: ScrollTextIcon,
		match: under('/harness')
	},
	{
		href: '/state',
		needs: 'sync:read',
		label: 'Claude state',
		icon: HardDriveIcon,
		match: under('/state'),
		on: () => live.anyHost('sync')
	},
	{
		href: '/workspace',
		needs: 'workspace:read',
		label: 'Workspace sync',
		icon: FolderSyncIcon,
		match: under('/workspace'),
		on: () => Boolean(live.hub?.features.workspace)
	},
	{
		href: '/settings',
		label: 'Settings',
		icon: SettingsIcon,
		match: under('/settings')
	}
];

/** The areas offered now. */
export const offered = (): Area[] => areas.filter((a) => a.on?.() ?? true);
