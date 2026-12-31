// What can be done to a session, in one list: the context menus and the
// "…" of rows and cards, the buttons pinned beside one, and their
// confirmations all come from here; `session-acts.svelte.ts` does them. Each
// names the permission its route needs: a token without it is shown the
// action switched off, with why.

import type { Component } from 'svelte';
import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
import CircleOffIcon from '@lucide/svelte/icons/circle-off';
import EraserIcon from '@lucide/svelte/icons/eraser';
import FolderKanbanIcon from '@lucide/svelte/icons/folder-kanban';
import LockOpenIcon from '@lucide/svelte/icons/lock-open';
import MonitorUpIcon from '@lucide/svelte/icons/monitor-up';
import PencilIcon from '@lucide/svelte/icons/pencil';
import OctagonXIcon from '@lucide/svelte/icons/octagon-x';
import PlayIcon from '@lucide/svelte/icons/play';
import ArrowRightLeftIcon from '@lucide/svelte/icons/arrow-right-left';
import {
	forgetSession,
	interruptSession,
	keepSessionOpen,
	openSession,
	renameSession,
	resolveSession,
	stopSession,
	type Session
} from './api/index';
import { access } from './access.svelte';
import type { Permission } from './api/types';
import { live } from './live/store.svelte';
import { projectMover } from './project-mover.svelte';
import { renamer } from './renamer.svelte';
import { busy, isBackground, label, movingNote } from './session';
import { resumableSession, starter } from './starter.svelte';

export type ActionId =
	| 'rename'
	| 'open'
	| 'interrupt'
	| 'resolve'
	| 'keep'
	| 'continue'
	| 'switch'
	| 'project'
	| 'kill'
	| 'forget';

export type Confirm = { title: string; body: string; button: string };

export type SessionAction = {
	id: ActionId;
	label: (s: Session) => string;
	icon: Component;
	/** The permission it needs. */
	needs: Permission;
	/** Ends the session (red in menus, a red confirm button). */
	destructive?: boolean;
	/** Offered for the session as it is now. */
	offered: (s: Session) => boolean;
	/** Why an offered action cannot run; it shows disabled with this. */
	blocked?: (s: Session) => string | null;
	/** Only opens a form or a sheet: nothing is done to the session yet. */
	opens?: boolean;
	/** Asks first. */
	confirm?: (s: Session) => Confirm;
	/** Does it; what to tell the owner afterwards, if anything. */
	run: (s: Session) => Promise<string | void>;
};

const running = (s: Session) => s.activity !== 'gone';
const online = (s: Session) => live.connected(s.host);
/** Whether another connected machine starts sessions. */
const movable = (s: Session) =>
	live.hosts.some((h) => h.name !== s.host && h.connected && h.features.launch);
const shortId = (s: Session) => s.short_id ?? s.id.slice(0, 8);

async function put(call: Promise<{ session: Session }>) {
	live.put((await call).session);
}

export const ACTIONS: SessionAction[] = [
	{
		id: 'rename',
		needs: 'sessions:manage',
		label: () => 'Rename…',
		icon: PencilIcon,
		offered: running,
		blocked: (s) => (online(s) ? null : `${s.host} is offline.`),
		opens: true,
		run: async (s) =>
			renamer.show({
				title: 'Rename the session',
				hint: "The name shows here at once; Claude Code takes it over at the session's next prompt.",
				now: label(s),
				max: 100,
				needs: 'sessions:manage',
				save: (name) => put(renameSession(s.id, name))
			})
	},
	{
		id: 'resolve',
		needs: 'sessions:manage',
		label: () => 'Wrap up',
		icon: CircleCheckIcon,
		offered: (s) =>
			running(s) && online(s) && s.hooked && !s.resolved && live.features(s.host).channel,
		blocked: (s) =>
			s.channel
				? null
				: s.asleep
					? 'Asleep: send it a message first, or kill it.'
					: 'Runs without the ccdash channel: wrap it up in its terminal.',
		confirm: (s) => ({
			title: `Wrap up “${label(s)}”?`,
			body:
				'Claude gets one last prompt, for the ccdash wrap-up skill: issues, progress and ' +
				'memories recorded, its claim released. The session closes when that turn ends; ' +
				'its conversation is kept.' +
				(s.activity === 'working' || s.activity === 'permission'
					? ' It is working now, so the wrap-up comes after this turn.'
					: ''),
			button: 'Wrap up'
		}),
		run: async (s) => {
			await put(resolveSession(s.id));
			return 'Wrapping up; it closes when that turn ends.';
		}
	},
	{
		id: 'keep',
		needs: 'sessions:manage',
		label: () => 'Keep open',
		icon: LockOpenIcon,
		offered: (s) => running(s) && Boolean(s.resolved),
		run: async (s) => {
			await put(keepSessionOpen(s.id));
			return 'It stays open after its wrap-up.';
		}
	},
	{
		id: 'interrupt',
		needs: 'sessions:stop',
		label: () => 'Interrupt',
		icon: OctagonXIcon,
		offered: (s) => running(s) && online(s) && s.hooked && busy(s),
		blocked: (s) => (s.interrupting ? 'Asked already: Claude stops at its next step.' : null),
		run: async (s) => {
			await put(interruptSession(s.id));
			return 'Claude stops at its next step.';
		}
	},
	{
		id: 'open',
		needs: 'sessions:manage',
		label: (s) => `Open on ${s.host}`,
		icon: MonitorUpIcon,
		offered: (s) => running(s) && online(s) && isBackground(s) && live.features(s.host).attach,
		run: async (s) => {
			await put(openSession(s.id));
			return `Opening on ${s.host}.`;
		}
	},
	{
		id: 'continue',
		needs: 'sessions:launch',
		label: () => 'Resume…',
		icon: PlayIcon,
		offered: (s) => !running(s) && Boolean(s.workspace),
		opens: true,
		run: async (s) => starter.show({ resume: resumableSession(s) })
	},
	{
		id: 'switch',
		needs: 'sessions:launch',
		label: () => 'Move or switch…',
		icon: ArrowRightLeftIcon,
		// NOTE: one asleep has nothing to stop: it leaves a machine that is away, too
		offered: (s) =>
			running(s) &&
			Boolean(s.workspace) &&
			!s.private_chat &&
			(online(s) ? isBackground(s) || movable(s) : s.asleep && movable(s)),
		blocked: movingNote,
		opens: true,
		run: async (s) => starter.show({ resume: resumableSession(s), switching: true })
	},
	{
		id: 'project',
		needs: 'sessions:manage',
		label: () => 'Change project…',
		icon: FolderKanbanIcon,
		offered: (s) => running(s) && Boolean(s.workspace),
		blocked: (s) => (online(s) ? null : `${s.host} is offline.`),
		opens: true,
		run: async (s) => void projectMover.show(s)
	},
	{
		id: 'kill',
		needs: 'sessions:stop',
		label: () => 'Kill',
		icon: CircleOffIcon,
		destructive: true,
		offered: (s) => running(s) && online(s),
		confirm: (s) => ({
			title: `Kill “${label(s)}” on ${s.host}?`,
			body: isBackground(s)
				? `Runs claude stop ${shortId(s)} on ${s.host}. The conversation is kept: continue it later from its page.`
				: `Sends SIGTERM to its Claude process${s.pid ? ` (pid ${s.pid})` : ''} on ${s.host}: ` +
					'the session in that terminal ends. The conversation is kept: continue it later from its page.',
			button: 'Kill'
		}),
		run: (s) => put(stopSession(s.id))
	},
	{
		id: 'forget',
		needs: 'sessions:manage',
		label: () => 'Forget',
		icon: EraserIcon,
		offered: (s) => running(s) && !online(s),
		confirm: (s) => ({
			title: `Forget “${label(s)}” on ${s.host}?`,
			body:
				`${s.host} is offline, so nothing can stop the session from here. Forgetting marks it ` +
				`ended on the hub; it comes back if ${s.host} reports it running again.`,
			button: 'Forget'
		}),
		run: (s) => put(forgetSession(s.id))
	}
];

/**
 * Why an offered action cannot run now.
 *
 * @returns The permission this token lacks for it, else what about the
 *   session stands in its way; null when it can run.
 */
export const whyNot = (a: SessionAction, s: Session): string | null =>
	access.why(a.needs) ?? a.blocked?.(s) ?? null;

/** Where a session that is wrapping up stands, for a line on its card and page. */
export function resolvedNote(s: Session): string | null {
	if (!s.resolved || s.activity === 'gone') return null;
	if (!s.resolved.wrapping_up) return 'Wrapping up: the prompt for it waits for Claude';
	return s.activity === 'idle' ? 'Wrapped up: closing' : 'Wrapping up, then it closes';
}
