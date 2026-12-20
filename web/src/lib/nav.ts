// The navigation registry: every area the sidebar shows, in three groups
// set apart by a line: the work (what runs, what is known), what is kept
// and measured around it, and the panel's own settings. Adding an area
// is one entry here plus its route folder. An area whose feature is off
// everywhere stays out of the sidebar and the palette (its route still
// answers). An area names the permission its page reads with (`needs`):
// a token without it is told so in one line where the page would be
// (the shell, `routes/+layout.svelte`).

import type { Component } from 'svelte';
import ActivityIcon from '@lucide/svelte/icons/activity';
import BarChart3Icon from '@lucide/svelte/icons/bar-chart-3';
import ComputerIcon from '@lucide/svelte/icons/computer';
import FileChartColumnIcon from '@lucide/svelte/icons/file-chart-column';
import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
import FolderKanbanIcon from '@lucide/svelte/icons/folder-kanban';
import FolderSyncIcon from '@lucide/svelte/icons/folder-sync';
import FilesIcon from '@lucide/svelte/icons/files';
import HardDriveIcon from '@lucide/svelte/icons/hard-drive';
import HistoryIcon from '@lucide/svelte/icons/history';
import ListIcon from '@lucide/svelte/icons/list';
import ScrollTextIcon from '@lucide/svelte/icons/scroll-text';
import SettingsIcon from '@lucide/svelte/icons/settings';
import SquareTerminalIcon from '@lucide/svelte/icons/square-terminal';
import type { Permission, Session } from './api/types';
import { live } from './live/store.svelte';
import { shown } from './session';

/** `work`: sessions and knowledge; `around`: files, figures, machines;
 * `panel`: its settings. */
export type Group = 'work' | 'around' | 'panel';

export type Area = {
	href: string;
	label: string;
	group: Group;
	icon: Component;
	/** Whether a path belongs to the area. */
	match: (path: string) => boolean;
	/** A count shown next to the entry. */
	badge?: (sessions: Session[]) => number;
	/** Whether the area is offered at all; always without. */
	on?: () => boolean;
	/** The permission its pages read with; without one any token reads them. */
	needs?: Permission;
};

const under = (prefix: string) => (path: string) =>
	path === prefix || path.startsWith(`${prefix}/`);

export const areas: Area[] = [
	{
		href: '/',
		needs: 'sessions:read',
		group: 'work',
		label: 'Now',
		icon: ActivityIcon,
		match: (path) => path === '/',
		badge: (sessions) =>
			sessions.filter((s) => s.activity === 'permission' || shown(s) === 'your_turn').length
	},
	{
		href: '/sessions',
		needs: 'sessions:read',
		group: 'work',
		label: 'Sessions',
		icon: ListIcon,
		match: under('/sessions'),
		badge: (sessions) => sessions.filter((s) => s.activity !== 'gone').length
	},
	{
		href: '/projects',
		needs: 'notes:read',
		group: 'work',
		label: 'Projects',
		icon: FolderKanbanIcon,
		match: (path) => under('/projects')(path) || under('/notes')(path)
	},
	{
		href: '/worktrees',
		needs: 'worktrees:read',
		group: 'work',
		label: 'Worktrees',
		icon: FolderGitIcon,
		match: under('/worktrees'),
		on: () => live.anyHost('worktrees')
	},
	{
		href: '/terminals',
		needs: 'shells:read',
		group: 'work',
		label: 'Terminals',
		icon: SquareTerminalIcon,
		match: under('/terminals'),
		on: () => live.anyHost('terminal')
	},
	{
		href: '/reports',
		needs: 'notes:read',
		group: 'work',
		label: 'Reports',
		icon: FileChartColumnIcon,
		match: under('/reports')
	},
	{
		href: '/files',
		needs: 'attachments:read',
		group: 'around',
		label: 'Files',
		icon: FilesIcon,
		match: under('/files'),
		on: () => Boolean(live.hub?.features.attachments)
	},
	{
		href: '/history',
		needs: 'sessions:read',
		group: 'around',
		label: 'History',
		icon: HistoryIcon,
		match: under('/history')
	},
	{
		href: '/analytics/overview',
		needs: 'analytics:read',
		group: 'around',
		label: 'Analytics',
		icon: BarChart3Icon,
		match: under('/analytics')
	},
	{
		href: '/machines',
		needs: 'sessions:read',
		group: 'around',
		label: 'Machines',
		icon: ComputerIcon,
		match: under('/machines')
	},
	{
		href: '/harness',
		needs: 'harness:read',
		group: 'around',
		label: 'Harness',
		icon: ScrollTextIcon,
		match: under('/harness')
	},
	{
		href: '/state',
		needs: 'sync:read',
		group: 'around',
		label: 'Claude state',
		icon: HardDriveIcon,
		match: under('/state'),
		on: () => live.anyHost('sync')
	},
	{
		href: '/workspace',
		needs: 'workspace:read',
		group: 'around',
		label: 'Workspace',
		icon: FolderSyncIcon,
		match: under('/workspace'),
		on: () => Boolean(live.hub?.features.workspace)
	},
	{
		href: '/settings',
		group: 'panel',
		label: 'Settings',
		icon: SettingsIcon,
		match: under('/settings')
	}
];

/** The areas offered now. */
export const offered = (): Area[] => areas.filter((a) => a.on?.() ?? true);
