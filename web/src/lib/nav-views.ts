// What the shell's rail and pane show. The rail has the daily areas on top
// and the views below them; the pane shows the open sessions, or in a view
// its pages. The page's address alone decides which, so a deep link lands
// in the right one.

import type { Component } from 'svelte';
import BellIcon from '@lucide/svelte/icons/bell';
import BookOpenIcon from '@lucide/svelte/icons/book-open';
import ChartColumnIcon from '@lucide/svelte/icons/chart-column';
import CoinsIcon from '@lucide/svelte/icons/coins';
import FolderGitIcon from '@lucide/svelte/icons/folder-git-2';
import FolderKanbanIcon from '@lucide/svelte/icons/folder-kanban';
import GaugeIcon from '@lucide/svelte/icons/gauge';
import HourglassIcon from '@lucide/svelte/icons/hourglass';
import LayersIcon from '@lucide/svelte/icons/layers';
import LayoutDashboardIcon from '@lucide/svelte/icons/layout-dashboard';
import MessagesSquareIcon from '@lucide/svelte/icons/messages-square';
import PaletteIcon from '@lucide/svelte/icons/palette';
import PenLineIcon from '@lucide/svelte/icons/pen-line';
import ServerIcon from '@lucide/svelte/icons/server';
import ServerCogIcon from '@lucide/svelte/icons/server-cog';
import SettingsIcon from '@lucide/svelte/icons/settings';
import ShieldCheckIcon from '@lucide/svelte/icons/shield-check';
import SmartphoneIcon from '@lucide/svelte/icons/smartphone';
import SplitIcon from '@lucide/svelte/icons/split';
import SquareTerminalIcon from '@lucide/svelte/icons/square-terminal';
import {
	SECTIONS as ANALYTICS,
	sectionOf as analyticsSection,
	type Section as AnalyticsSection
} from './analytics';
import { attention } from './attention.svelte';
import { proposals } from './proposals.svelte';
import { areas, type Area } from './nav';
import { SECTIONS as SETTINGS, sectionOf, type Section as SettingsSection } from './settings';
import { workspaces } from './workspaces.svelte';

export type NavItem = {
	href: string;
	label: string;
	icon: Component;
	match: (path: string) => boolean;
	/** One line under the page's title. */
	about?: string;
	/** The area it is, for its count and whether it is offered. */
	area?: Area;
	/** How many things in it want the owner. */
	wants?: () => number;
};
export type NavGroup = { label?: string; items: NavItem[] };
export type ViewId = 'insights' | 'system' | 'settings';
export type NavView = {
	id: ViewId;
	label: string;
	icon: Component;
	/** Its first page. */
	entry: string;
	groups: NavGroup[];
};

const WANTS: Record<string, () => number> = {
	'/workspaces': () => workspaces.questions.length,
	'/workspace': () => attention.workspace,
	'/state': () => attention.state,
	'/harness': () => proposals.waiting.length
};

const areaItem = (href: string): NavItem => {
	const area = areas.find((a) => a.href === href);
	if (!area) throw new Error(`no area ${href}`);
	return { href, label: area.label, icon: area.icon, match: area.match, area, wants: WANTS[href] };
};

const SETTINGS_ITEMS: Record<SettingsSection, [Component, string]> = {
	composer: [PenLineIcon, 'The field you write prompts in: keys, editor, templates.'],
	appearance: [PaletteIcon, 'Theme, colours and size, on this device and on all of them.'],
	notifications: [BellIcon, 'What reaches you, on which device, and when.'],
	terminals: [SquareTerminalIcon, 'The shells your machines keep, and for how long.'],
	knowledge: [BookOpenIcon, 'What the notes keep and what sessions are given of them.'],
	devices: [SmartphoneIcon, 'Phones, browsers and programs that may talk to the hub.'],
	deployment: [ServerIcon, "What the daemons' files say. Shown here, changed there."]
};
const ANALYTICS_ICONS: Record<AnalyticsSection, Component> = {
	overview: LayoutDashboardIcon,
	waits: HourglassIcon,
	parallel: SplitIcon,
	limits: GaugeIcon,
	projects: FolderKanbanIcon,
	worktrees: FolderGitIcon,
	turns: MessagesSquareIcon,
	context: LayersIcon,
	tokens: CoinsIcon,
	permissions: ShieldCheckIcon
};

const setting = (id: SettingsSection): NavItem => ({
	href: `/settings/${id}`,
	label: SETTINGS.find(([s]) => s === id)?.[1] ?? id,
	icon: SETTINGS_ITEMS[id][0],
	about: SETTINGS_ITEMS[id][1],
	match: (path) => path.startsWith('/settings/') && sectionOf(path.split('/')[2]) === id
});

/** The daily areas, in the rail's order. */
export const daily: NavItem[] = [
	'/',
	'/sessions',
	'/projects',
	'/worktrees',
	'/terminals',
	'/reports',
	'/files'
].map(areaItem);

/** The views with pages of their own, below the daily areas. */
export const views: NavView[] = [
	{
		id: 'insights',
		label: 'Insights',
		icon: ChartColumnIcon,
		entry: '/analytics/overview',
		groups: [
			{ items: [areaItem('/history')] },
			{
				label: 'Analytics',
				items: ANALYTICS.map(([id, label]) => ({
					href: `/analytics/${id}`,
					label,
					icon: ANALYTICS_ICONS[id],
					match: (path) =>
						path.startsWith('/analytics/') && analyticsSection(path.split('/')[2]) === id
				}))
			}
		]
	},
	{
		id: 'system',
		label: 'System',
		icon: ServerCogIcon,
		entry: '/machines',
		groups: [
			{ items: ['/machines', '/workspaces', '/workspace', '/state'].map(areaItem) },
			{ items: [areaItem('/harness')] }
		]
	},
	{
		id: 'settings',
		label: 'Settings',
		icon: SettingsIcon,
		entry: '/settings/composer',
		groups: [
			{
				label: 'How you work',
				items: [
					setting('composer'),
					setting('notifications'),
					setting('appearance'),
					setting('terminals')
				]
			},
			{
				label: 'The hub',
				items: [setting('knowledge'), setting('devices'), setting('deployment')]
			}
		]
	}
];

/** The item is offered: its area is on. */
export const isOffered = (item: NavItem): boolean => item.area?.on?.() ?? true;

/** How much in these groups wants the owner. */
export const wantsOf = (groups: NavGroup[]): number =>
	groups.flatMap((g) => g.items).reduce((n, item) => n + (item.wants?.() ?? 0), 0);

/**
 * The view a page belongs to.
 *
 * @param path - The page's path.
 * @returns The view one of whose items claims the path; none for a daily area.
 */
export const viewOf = (path: string): NavView | undefined =>
	views.find((v) => v.groups.some((g) => g.items.some((i) => i.match(path))));

/** The item of a view that a path is on. */
export const itemOf = (view: NavView | undefined, path: string): NavItem | undefined =>
	view?.groups.flatMap((g) => g.items).find((i) => i.match(path));
