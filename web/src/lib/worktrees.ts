// What the panel derives from a worktree: where it stands, whether it can
// go, the commands that land its work, its diff cut into files, its copies
// on the machines as one task, and the tool calls of a chat that made or
// removed one.

import type {
	HostWorktrees,
	Item,
	Removal,
	Session,
	UnitState,
	UnitView,
	WorktreeView
} from './api/types';
import { query } from './api/client';
import { plural } from './format';
import { STATE } from './workspace';

/** A worktree as a machine reports it; the sessions in it do not matter
 * here. */
type Worktree = Omit<WorktreeView, 'sessions'>;

export type Standing = { text: string; tone: 'destructive' | 'default' | 'secondary' };

/** Whether a worktree can be tried in its repository's base checkout: one
 * in the sessions' place that holds something the base checkout lacks. */
export const tryable = (w: Worktree) =>
	!w.missing && repoOf(w) !== null && w.changed + w.untracked + (w.ahead ?? 0) > 0;

/** What stands between a worktree and its removal, most pressing first. */
export function standing(w: Worktree): Standing {
	if (w.missing) return { text: 'directory gone', tone: 'destructive' };
	const parts = [
		w.changed ? `${w.changed} changed` : null,
		w.untracked ? `${w.untracked} new` : null,
		w.ahead ? `${plural(w.ahead, 'commit')} to land` : null
	].filter(Boolean);
	if (parts.length) return { text: parts.join(' · '), tone: 'default' };
	return { text: 'nothing of its own', tone: 'secondary' };
}

export type SyncNote = {
	/** The unit's state on the machine, for a chip; null when words say it. */
	state: UnitState | null;
	text: string;
	/** What the state leaves unsaid, for a tooltip. */
	detail: string | null;
};

/** Where a worktree stands between machines, for its card: how its unit
 * stands where it travels, where it was removed when this copy is left,
 * or that it stays on its machine. Null for a worktree that is no unit. */
export function syncNote(w: Worktree): SyncNote | null {
	const s = w.sync;
	if (!s) return null;
	if (s.removed_on) {
		// NOTE: no copy of the removed one: another worktree under its name
		const text = !s.copy
			? `stays here: a copy of the one removed on ${s.removed_on} holds its name`
			: s.detail
				? `removed on ${s.removed_on}, kept here`
				: `removed on ${s.removed_on}, goes here too`;
		return { state: null, text, detail: s.copy ? s.detail : null };
	}
	if (!s.travels) return { state: null, text: 'stays on this machine', detail: null };
	if (!s.state) return { state: null, text: 'travels, not in step here yet', detail: null };
	return {
		state: s.state,
		text: s.conflicts ? plural(s.conflicts, 'conflict') : '',
		detail: s.detail
	};
}

/** Nothing is lost with it: its directory is gone, or it holds no
 * uncommitted file and no commit its base checkout lacks. */
export const removable = (w: Worktree) =>
	w.missing || (w.changed === 0 && w.untracked === 0 && w.ahead === 0);

/** The base checkout of a worktree in the sessions' place
 * (`<repo>/.claude/worktrees/<name>`); null for one made elsewhere. */
export function repoOf(w: Worktree): string | null {
	const at = w.path.lastIndexOf('/.claude/worktrees/');
	return at < 0 ? null : w.path.slice(0, at);
}

const quoted = (text: string) =>
	/^[\w@%+=:,./-]+$/.test(text) ? text : `'${text.replaceAll("'", "'\\''")}'`;

/** The commands that land a worktree's work and then remove it, each
 * line running on its own. Empty when there is nothing to do by hand. */
export function landing(w: Worktree): string[] {
	if (w.missing) return [];
	const repo = repoOf(w);
	const uncommitted = w.changed + w.untracked > 0;
	const lines: string[] = [];
	// NOTE: git merges into no checkout that holds the same files uncommitted
	if (repo && w.tried) lines.push(`ccdash worktree back ${quoted(repo)}`);
	if (uncommitted) {
		lines.push(`git -C ${quoted(w.path)} add -A`);
		lines.push(`git -C ${quoted(w.path)} commit -m "<subject>"`);
	}
	if (repo && w.branch && (uncommitted || (w.ahead ?? 0) > 0)) {
		lines.push(`git -C ${quoted(repo)} merge${w.behind ? '' : ' --ff-only'} ${quoted(w.branch)}`);
		lines.push(`ccdash worktree remove ${quoted(repo)} ${quoted(w.name)}`);
	}
	return lines;
}

export type DiffFile = { path: string; text: string };

/** A unified diff cut into its files, in the diff's order. */
export function diffFiles(diff: string): DiffFile[] {
	const files: DiffFile[] = [];
	for (const part of diff.split(/^(?=diff --git )/m)) {
		if (!part.startsWith('diff --git ')) continue;
		const now = /^\+\+\+ b\/(.+)$/m.exec(part)?.[1];
		const before = /^--- a\/(.+)$/m.exec(part)?.[1];
		const named = /^diff --git a\/(.+?) b\//.exec(part)?.[1];
		files.push({ path: now ?? before ?? named ?? '?', text: part.replace(/\n$/, '') });
	}
	return files;
}

/** A worktree on one machine: one copy of its task. */
export type Copy = WorktreeView & {
	host: string;
	at: number;
	/** Sessions seen at work in it before: a new turn has changed no file yet. */
	worked?: string[];
};

/** Every machine's worktrees as copies, in one list. */
export const copiesOf = (hosts: HostWorktrees[]): Copy[] =>
	hosts.flatMap((h) => h.worktrees.map((w) => ({ ...w, host: h.host, at: h.at })));

/** The page of one copy. */
export const worktreeHref = (w: { host: string; path: string }) =>
	`/worktrees/view${query({ host: w.host, path: w.path })}`;

/** A worktree as a task: its copies on the machines read as one row. */
export type Task = {
	/** Its unit where worktrees travel, else `<host>:<path>`. */
	key: string;
	unit: string | null;
	workspace: string;
	project: string | null;
	name: string;
	/** One per machine, by machine name. */
	copies: Copy[];
	/** The copy the row's figures are of: where a session is, else where the
	 * newest change is. */
	lead: Copy;
	/** The sessions around it, the one it was made for first. */
	sessions: string[];
	/** The newest change on any machine, in milliseconds. */
	changedAt: number;
	/** Conflicts open in it, on all machines. */
	conflicts: number;
	/** A copy here outlived the worktree's removal elsewhere. */
	kept: boolean;
};

const rank = (c: Copy) => (c.missing ? 0 : c.sessions.length ? 2 : 1);

/**
 * The copies grouped into tasks: one per unit where worktrees travel, one
 * per copy where they do not.
 *
 * @param copies - Every machine's worktrees ({@link copiesOf}).
 * @returns The tasks, by workspace, repository and name.
 */
export function tasksOf(copies: Copy[]): Task[] {
	const groups: Record<string, Copy[]> = {};
	for (const c of copies) (groups[c.unit ?? `${c.host}:${c.path}`] ??= []).push(c);
	return Object.entries(groups)
		.map(([key, group]): Task => {
			const sorted = [...group].sort((a, b) => a.host.localeCompare(b.host));
			const lead = sorted.reduce((best, c) =>
				rank(c) > rank(best) || (rank(c) === rank(best) && c.changed_at > best.changed_at)
					? c
					: best
			);
			const makers = sorted.map((c) => c.made_by).filter((id): id is string => id !== null);
			return {
				key,
				unit: lead.unit,
				workspace: lead.workspace,
				project: lead.project,
				name: lead.name,
				copies: sorted,
				lead,
				sessions: [...new Set([...makers, ...sorted.flatMap((c) => c.sessions)])],
				changedAt: Math.max(...sorted.map((c) => (c.missing ? 0 : c.changed_at))),
				conflicts: sorted.reduce((sum, c) => sum + (c.sync?.conflicts ?? 0), 0),
				kept: sorted.some((c) => Boolean(c.sync?.removed_on && c.sync.copy))
			};
		})
		.sort(
			(a, b) =>
				a.workspace.localeCompare(b.workspace) ||
				(a.project ?? '').localeCompare(b.project ?? '') ||
				a.name.localeCompare(b.name) ||
				a.key.localeCompare(b.key)
		);
}

/** A task holds work on some machine: nothing of it may be lost. */
export const holdsWork = (t: Task) => t.copies.some((c) => !removable(c));

/** The repository a task belongs to, as the filters name it. */
export const repoKey = (t: { workspace: string; project: string | null }) =>
	`${t.workspace}/${t.project ?? '.'}`;

/** What a task can be filtered by; a task is in several at once. */
export type TaskState = 'work' | 'clean' | 'kept' | 'conflicts' | 'orphan';

/** The state filter's choices, in the order they are listed. */
export const TASK_STATES: { value: TaskState; label: string }[] = [
	{ value: 'work', label: 'Has work' },
	{ value: 'clean', label: 'Nothing of its own' },
	{ value: 'kept', label: 'Kept after removal' },
	{ value: 'conflicts', label: 'Conflicts' },
	{ value: 'orphan', label: 'No running session' }
];

/**
 * The states a task is in.
 *
 * @param t - The task.
 * @param running - Whether a running session works in it or had it made.
 * @returns Its states, for the state filter.
 */
export function taskStates(t: Task, running: boolean): TaskState[] {
	return [
		holdsWork(t) ? 'work' : 'clean',
		t.kept ? 'kept' : null,
		t.conflicts > 0 ? 'conflicts' : null,
		running ? null : 'orphan'
	].filter((state): state is TaskState => state !== null);
}

/** What the filters and the search of the Worktrees area go by, per task. */
export type TaskFacts = { t: Task; repo: string; states: TaskState[] };

/**
 * Whether a task passes the area's filters: one of the chosen
 * repositories, and one of the chosen states; nothing chosen is any.
 */
export const passesFilters = (
	facts: TaskFacts,
	repos: readonly string[],
	states: readonly string[]
): boolean =>
	(!repos.length || repos.includes(facts.repo)) &&
	(!states.length || states.some((state) => facts.states.includes(state as TaskState)));

/** How a task stands on one machine, for its chip in the row. */
export type MachineChip = {
	host: string;
	/** The copy there; null for a machine the sync names without one. */
	copy: Copy | null;
	label: string;
	/** The dot's colour class. */
	dot: string;
	busy: boolean;
	title: string;
};

/**
 * One chip per machine a task is on, or is expected on by the sync.
 *
 * @param task - The task.
 * @param unit - Its unit as the workspace view has it, when it travels.
 * @param removal - Where it was removed while copies are left, if so.
 * @returns The chips, by machine name.
 */
export function machineChips(
	task: Task,
	unit: UnitView | null = null,
	removal: Removal | null = null
): MachineChip[] {
	const chips: Record<string, MachineChip> = {};
	for (const c of task.copies) {
		const s = c.sync;
		let label = 'local';
		let dot = 'bg-idle';
		let busy = false;
		let detail = s?.detail ?? null;
		if (c.missing) {
			label = 'directory gone';
			dot = 'bg-critical';
		} else if (s?.removed_on) {
			label = !s.copy ? 'stays here' : s.detail ? 'kept' : 'going';
			dot = s.copy && s.detail ? 'bg-permission' : 'bg-idle';
			detail = !s.copy
				? `a copy of the one removed on ${s.removed_on} holds its name`
				: (s.detail ?? `removed on ${s.removed_on}`);
		} else if (s && !s.travels) {
			label = 'stays here';
		} else if (s?.state) {
			label = s.conflicts ? plural(s.conflicts, 'conflict') : STATE[s.state].label;
			dot = STATE[s.state].dot;
			busy = Boolean(STATE[s.state].busy);
		} else if (s) {
			label = 'not in step yet';
			dot = 'bg-parked';
		}
		chips[c.host] = {
			host: c.host,
			copy: c,
			label,
			dot,
			busy,
			title: `${c.host}: ${label}${detail ? ` · ${detail}` : ''}`
		};
	}
	// NOTE: machines the sync expects it on that report no worktree (being made, removed there)
	for (const [host, status] of Object.entries(unit?.hosts ?? {})) {
		if (chips[host] || status.state === 'in_step') continue;
		const info = STATE[status.state];
		chips[host] = {
			host,
			copy: null,
			label: info.label,
			dot: info.dot,
			busy: Boolean(info.busy),
			title: `${host}: ${info.label}${status.detail ? ` · ${status.detail}` : ''}`
		};
	}
	if (removal && !chips[removal.by])
		chips[removal.by] = {
			host: removal.by,
			copy: null,
			label: 'removed',
			dot: 'bg-idle',
			busy: false,
			title: `${removal.by}: removed here`
		};
	return Object.values(chips).sort((a, b) => a.host.localeCompare(b.host));
}

/**
 * The worktrees a session works in on its machine: those it runs in or
 * changed a file in, in this turn or one before, the one its directory
 * lies in, those made for it.
 *
 * @param s - The session.
 * @param copies - Every machine's worktrees.
 * @returns Its worktrees, the one it runs in first.
 */
export function sessionWorktrees(s: Session, copies: Copy[]): Copy[] {
	const inside = (c: Copy) => s.cwd === c.path || s.cwd.startsWith(`${c.path}/`);
	return copies
		.filter((c) => c.host === s.host)
		.filter(
			(c) =>
				inside(c) ||
				c.sessions.includes(s.id) ||
				c.made_by === s.id ||
				Boolean(c.worked?.includes(s.id))
		)
		.sort((a, b) => Number(inside(b)) - Number(inside(a)) || b.changed_at - a.changed_at);
}

type Tool = Extract<Item, { kind: 'tool' }>;

/** A tool call that made, entered, left or removed a worktree. */
export type WorktreeEvent = {
	op: 'new' | 'enter' | 'exit' | 'remove';
	/** The worktree's name or path, when the call says it. */
	name: string | null;
	/** What the hub kept of a plugin call's arguments: the task, its
	 * repository or the start of its branch. */
	hint: string | null;
};

const DOOR = /(?:^|[\s;&|(])ccdash\s+worktree\s+(new|remove)\s+\S+\s+([^\s;&|)]+)/;
// NOTE: `-b <branch>` and `-B <branch>` take a word; the other flags stand alone
const GIT =
	/(?:^|[\s;&|(])git(?:\s+-C\s+\S+)?\s+worktree\s+(add|remove)\s+(?:-[bB]\s+\S+\s+|-\S+\s+)*([^\s;&|)]+)/;

/**
 * Reads a finished tool call as a worktree being made or removed: the
 * plugin's `worktree_new` and `worktree_remove`, `ccdash worktree …` and
 * `git worktree add|remove` in a shell, Claude Code's own `EnterWorktree`
 * and `ExitWorktree`.
 *
 * @param item - A tool call of a conversation.
 * @returns The event, or null for any other call and for a failed one.
 *
 * @example
 * worktreeEvent({ name: 'Bash', command: 'ccdash worktree new app fix-login', … })
 * // { op: 'new', name: 'fix-login', hint: null }
 */
export function worktreeEvent(item: Tool): WorktreeEvent | null {
	if (!item.ok) return null;
	const plugin = /^mcp__.*ccdash.*__worktree_(new|remove)$/.exec(item.name);
	if (plugin) return { op: plugin[1] as 'new' | 'remove', name: null, hint: item.summary || null };
	if (item.name === 'EnterWorktree') return { op: 'enter', name: item.summary || null, hint: null };
	if (item.name === 'ExitWorktree') return { op: 'exit', name: null, hint: null };
	if (item.name !== 'Bash') return null;
	const command = item.command ?? item.summary;
	const door = DOOR.exec(command);
	if (door) return { op: door[1] as 'new' | 'remove', name: door[2], hint: null };
	const git = GIT.exec(command);
	if (git) return { op: git[1] === 'add' ? 'new' : 'remove', name: git[2], hint: null };
	return null;
}

const lastPart = (path: string) => path.replace(/\/+$/, '').split('/').pop() ?? path;

/** How far a worktree's making may lie from the call that made it. */
const MADE_WITHIN_MS = 120_000;

/**
 * The worktree a call was about, among those the machines report now.
 *
 * @param event - What the call did.
 * @param at - When the call ran, in milliseconds.
 * @param session - The session of the call (the earlier one in a chat that
 *   continues a copy).
 * @param host - That session's machine.
 * @param copies - Every machine's worktrees.
 * @returns The worktree, or null when it is gone or cannot be told.
 */
export function eventWorktree(
	event: WorktreeEvent,
	at: number,
	session: string,
	host: string,
	copies: Copy[]
): Copy | null {
	const here = copies.filter((c) => c.host === host);
	const mine = (c: Copy) => c.made_by === session || c.sessions.includes(session);
	if (event.op === 'new') {
		const made = here
			.filter((c) => c.made_by === session && c.made_at !== null)
			.map((c) => ({ c, off: Math.abs((c.made_at ?? 0) - at) }))
			.filter((x) => x.off <= MADE_WITHIN_MS)
			.sort((a, b) => a.off - b.off);
		if (made.length) return made[0].c;
	}
	const named = event.name ?? event.hint;
	if (!named) return null;
	const matches = here.filter((c) => c.path === named || c.name === lastPart(named));
	return matches.find(mine) ?? (matches.length === 1 ? matches[0] : null);
}

/**
 * What to call the worktree of an event that no machine reports any more.
 *
 * @param event - What the call did.
 * @param copies - Every machine's worktrees, to tell a repository's name
 *   from a task's in a plugin call's hint.
 * @param project - The session's project.
 * @returns The worktree's name, or null when the call does not say.
 */
export function eventName(
	event: WorktreeEvent,
	copies: Copy[],
	project: string | null
): string | null {
	if (event.name) return lastPart(event.name);
	const hint = event.hint;
	if (!hint || hint === project || copies.some((c) => c.project === hint)) return null;
	return hint;
}
