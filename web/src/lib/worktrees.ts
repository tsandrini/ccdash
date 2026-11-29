// What the panel derives from a worktree: where it stands, whether it can
// go, the commands that land its work, and its diff cut into files.

import type { UnitState, WorktreeView } from './api/types';

/** A worktree as a machine reports it; the sessions in it do not matter
 * here. */
type Worktree = Omit<WorktreeView, 'sessions'>;
import { plural } from './format';

export type Standing = { text: string; tone: 'destructive' | 'default' | 'secondary' };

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
