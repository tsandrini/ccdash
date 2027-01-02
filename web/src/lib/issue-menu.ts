// What can be done with an issue on the board: a session to work on it,
// its priority, closing it and opening it again.

import CheckIcon from '@lucide/svelte/icons/check';
import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
import ChevronUpIcon from '@lucide/svelte/icons/chevron-up';
import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
import MinusIcon from '@lucide/svelte/icons/minus';
import PlayIcon from '@lucide/svelte/icons/play';
import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
import { access } from './access.svelte';
import { Unauthorized } from './api/client';
import { noteOp } from './api/index';
import type { Issue, Priority } from './api/types';
import { live } from './live/store.svelte';
import type { Menu, MenuItem } from './menu';
import { copyLink, newTab } from './menu-links';
import { notePanel } from './notepanel.svelte';
import { noteHref } from './notes';
import { projects } from './projects.svelte';
import { starter } from './starter.svelte';
import { told } from './told.svelte';

/** Opens the start sheet for a session on an issue, in its workspace and project. */
export const workOn = (ws: string, issue: Pick<Issue, 'slug' | 'title' | 'project'>) =>
	starter.show({ ws, project: issue.project, issue: { slug: issue.slug, title: issue.title } });

/** Why no session can be started on one now, whatever the token may. */
export const noHost = () =>
	live.hosts.some((h) => h.connected) ? undefined : 'No machine is connected.';

/**
 * Changes an issue and loads the board again; a failure is told at the foot
 * of the page.
 *
 * @param change - Its new status or priority; what is left out stays.
 * @returns Whether the hub took it.
 */
export async function changeIssue(
	ws: string,
	issue: Pick<Issue, 'slug' | 'title'>,
	change: { status?: 'open' | 'closed'; priority?: Priority }
): Promise<boolean> {
	try {
		await noteOp(ws, issue.slug, {
			op: 'issue_update',
			slug: issue.slug,
			status: change.status ?? null,
			priority: change.priority ?? null,
			title: null,
			body: null,
			comment: null
		});
		projects.schedule(ws);
		return true;
	} catch (e) {
		if (e instanceof Unauthorized) live.needToken = true;
		else told.say(`${issue.title}: ${(e as Error).message}`, true);
		return false;
	}
}

const PRIORITIES: [Priority, MenuItem['icon']][] = [
	['high', ChevronUpIcon],
	['normal', MinusIcon],
	['low', ChevronDownIcon]
];

/** The menu of an issue, for its card on the board. */
export function issueMenu(ws: string, issue: Issue): Menu {
	const href = noteHref(ws, issue.slug);
	const write = access.why('notes:write');
	const closed = issue.status === 'archived';
	return {
		label: issue.title,
		href,
		groups: [
			[
				{
					id: 'open',
					label: 'Open',
					icon: CircleDotIcon,
					run: () => notePanel.show(ws, issue.slug)
				},
				newTab(href)
			],
			closed || issue.working
				? []
				: [
						{
							id: 'work',
							label: 'Work on this…',
							icon: PlayIcon,
							why: access.why('sessions:launch') ?? noHost(),
							run: () => workOn(ws, issue)
						}
					],
			closed
				? []
				: PRIORITIES.filter(([p]) => p !== issue.priority).map(([p, icon]) => ({
						id: `priority-${p}`,
						label: `Priority: ${p}`,
						icon,
						why: write,
						run: () => changeIssue(ws, issue, { priority: p })
					})),
			[copyLink(href)],
			[
				{
					id: 'close',
					label: closed ? 'Reopen' : 'Close',
					icon: closed ? RotateCcwIcon : CheckIcon,
					why: write,
					run: () => changeIssue(ws, issue, { status: closed ? 'open' : 'closed' })
				}
			]
		]
	};
}
