// The context menus of the session list: a session's, open or earlier, and
// a project heading's.

import { goto } from '$app/navigation';
import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
import ExternalLinkIcon from '@lucide/svelte/icons/external-link';
import FolderKanbanIcon from '@lucide/svelte/icons/folder-kanban';
import LinkIcon from '@lucide/svelte/icons/link';
import MessageSquarePlusIcon from '@lucide/svelte/icons/message-square-plus';
import PlayIcon from '@lucide/svelte/icons/play';
import { access } from './access.svelte';
import { ACTIONS, whyNot, type ActionId } from './actions';
import { Unauthorized } from './api/client';
import { fetchSession, type Session } from './api/index';
import { live } from './live/store.svelte';
import type { Menu, MenuItem } from './menu';
import { newNoteHref, projectHref } from './notes';
import { OUTSIDE } from './past';
import { label } from './session';
import { acts } from './session-acts.svelte';
import { resumableSession, starter } from './starter.svelte';
import { told } from './told.svelte';
import { copyText } from './utils';

/** What the browser's own menu has for a link, which ours takes the place of. */
const newTab = (href: string): MenuItem => ({
	id: 'new-tab',
	label: 'Open in new tab',
	icon: ExternalLinkIcon,
	href
});
const copyLink = (href: string): MenuItem => ({
	id: 'copy-link',
	label: 'Copy link',
	icon: LinkIcon,
	run: async () => {
		const copied = await copyText(new URL(href, location.origin).href);
		told.say(copied ? 'Link copied.' : 'The browser did not let the link be copied.', !copied);
	}
});

/**
 * What can be done to a session now, as rows.
 *
 * @param s - The session.
 * @param omit - What is offered beside the menu already, or makes no sense there.
 * @returns What ends it is in the second group, the rest in the first.
 */
export function sessionItems(s: Session, omit: readonly ActionId[] = []): MenuItem[][] {
	const offered = ACTIONS.filter((a) => !omit.includes(a.id) && a.offered(s));
	const rows = (ends: boolean) =>
		offered
			.filter((a) => Boolean(a.destructive) === ends)
			.map((a): MenuItem => {
				const name = a.label(s);
				return {
					id: a.id,
					label: a.confirm && !name.endsWith('…') ? `${name}…` : name,
					icon: a.icon,
					destructive: a.destructive,
					why: whyNot(a, s),
					run: () => acts.start(a, s)
				};
			});
	return [rows(false), rows(true)];
}

/** The menu of a session the hub follows, for its row or its card. */
export function sessionMenu(s: Session, href = `/sessions/${s.id}`): Menu {
	const [can, ends] = sessionItems(s);
	return { label: label(s), groups: [[newTab(href)], can, [copyLink(href)], ends] };
}

let resuming = '';

/** Opens the start sheet to go on with a session the hub no longer follows. */
async function resume(id: string) {
	resuming = id;
	try {
		const { session } = await fetchSession(id, { limit: 1 });
		// NOTE: another was picked meanwhile, or the sheet is open for something else
		if (resuming !== id || starter.open) return;
		if (session.activity !== 'gone') told.say('It is running now: open it instead.', true);
		else if (!session.workspace) told.say(OUTSIDE, true);
		else starter.show({ resume: resumableSession(session) });
	} catch (e) {
		if (e instanceof Unauthorized) live.needToken = true;
		else told.say((e as Error).message, true);
	}
}

/** The menu of a row of the session list, whether the session is open or not. */
export function rowMenu(row: {
	id: string;
	href: string;
	title: string;
	workspace: string | null;
}): Menu {
	const s = live.sessions.get(row.id);
	if (s) return sessionMenu(s, row.href);
	const again: MenuItem = {
		id: 'continue',
		label: 'Resume…',
		icon: PlayIcon,
		why: access.why('sessions:launch') ?? (row.workspace ? null : OUTSIDE),
		run: () => resume(row.id)
	};
	return { label: row.title, groups: [[newTab(row.href)], [again], [copyLink(row.href)]] };
}

/**
 * The menu of a project's heading.
 *
 * @param ws - Its workspace; without one there is nothing to do with it.
 * @param project - The project; null is the workspace's own directory.
 * @param name - What the heading reads.
 */
export function projectMenu(ws: string | null, project: string | null, name: string): Menu | null {
	if (!ws) return null;
	return {
		label: name,
		groups: [
			[
				{
					id: 'session',
					label: 'New session…',
					icon: MessageSquarePlusIcon,
					why: access.why('sessions:launch'),
					run: () => starter.show({ ws, project: project ?? undefined })
				},
				{
					id: 'issue',
					label: 'New issue…',
					icon: CircleDotIcon,
					why: access.why('notes:write'),
					run: () => goto(newNoteHref(ws, 'issue', project))
				}
			],
			[
				{
					id: 'open',
					label: project ? 'Open project' : 'Open workspace',
					icon: FolderKanbanIcon,
					run: () => goto(projectHref(ws, project))
				}
			]
		]
	};
}
