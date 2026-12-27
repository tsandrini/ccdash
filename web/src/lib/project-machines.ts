// A project on the machines, for New project and its Settings: what each
// has where the project lies (`<the workspace there>/<name>`), what it is
// going to do, and what the owner is asked. Within a workspace a name is
// one project, so a directory of the name either is it or stands in its way.

import type { ProjectDo, ProjectMachine } from './api/types';
import { filesLabel, machinesText, sameFiles, type FilesLabel } from './machine-files.ts';
import { factsText } from './workspace-registry.ts';

/** What the owner said of a machine; `no`: nothing is made there. */
export type ProjectSay = ProjectDo | 'no';

/** A machine in New project. */
export type ProjectRow = {
	host: string;
	path: string;
	/** It has the project afterwards. */
	on: boolean;
	/** There is nothing to choose. */
	fixed: boolean;
	/** There is a directory, and nobody said yet that it is the project. */
	asks: boolean;
	text: string;
	files: FilesLabel | null;
	/** What the hub is told; none where nothing is said of it. */
	body: ProjectDo | null;
};

/** What a machine has there: "a git repository, github.com/me/shop". */
export function thereText(m: ProjectMachine): string {
	if (!m.facts) return 'a directory, when it last said';
	const { git, repo } = m.facts;
	if (!git) return `a directory without git, ${factsText(m.facts)}`;
	if (!repo) return 'a git repository';
	if (repo.remotes.length) return `a git repository, ${repo.remotes[0]}`;
	return repo.empty ? 'a git repository without a commit' : 'a git repository without a remote';
}

/** The machine that makes a new project unless the owner says otherwise:
 * the one this device sits on, else the first that can. One, not all: each
 * `git init` is a repository of its own. */
export function makerOf(machines: ProjectMachine[], here: string | null): string {
	const can = machines.filter((m) => m.state === 'not_there' && !m.problem);
	return (can.find((m) => m.host === here) ?? can[0])?.host ?? '';
}

/** What each machine is to do, by name; a machine the sync brings the
 * project to does nothing. */
function parts(
	machines: ProjectMachine[],
	picked: string,
	maker: string,
	said: Record<string, ProjectSay>
): Map<string, ProjectDo> {
	const out = new Map<string, ProjectDo>();
	const there = machines.filter((m) => m.state === 'there');
	for (const m of there) if (m.host === picked || said[m.host] === 'use') out.set(m.host, 'use');
	// NOTE: the same repository as one that is the project is the project too
	for (const m of there) {
		if (m.alike?.same && out.has(m.alike.host)) out.set(m.host, 'use');
	}
	if (picked) return out;
	const makers = machines.filter((m) => {
		if (m.state !== 'not_there' || m.problem) return false;
		const say = said[m.host];
		return say === undefined ? m.host === maker && !out.size : say === 'make';
	});
	// NOTE: the one that is meant to first: of two the sync has as one, one makes it
	makers.sort((a, b) => Number(b.host === maker) - Number(a.host === maker));
	for (const m of makers) {
		const brought = machines.some((n) => n !== m && out.has(n.host) && sameFiles(m, n));
		if (!brought) out.set(m.host, 'make');
	}
	return out;
}

/**
 * The machines of New project, with what each is going to do.
 *
 * @param machines - as the hub's check has them
 * @param picked - the machine an existing directory was picked on; '' for a
 *   new one
 * @param maker - the machine that makes a new one unless the owner says
 *   otherwise ([`makerOf`])
 * @param said - what the owner said, by machine
 */
export function projectRows(
	machines: ProjectMachine[],
	picked: string,
	maker: string,
	said: Record<string, ProjectSay>
): ProjectRow[] {
	const does = parts(machines, picked, maker, said);
	const making = [...does].filter(([, part]) => part === 'make').map(([host]) => host);
	return machines.map((m) => {
		const row = (text: string, rest: Partial<ProjectRow> = {}): ProjectRow => ({
			host: m.host,
			path: m.path,
			on: false,
			fixed: true,
			asks: false,
			text,
			files: filesLabel(m),
			body: null,
			...rest
		});
		const own = does.get(m.host) ?? null;
		const brought = machines.some((n) => n !== m && does.has(n.host) && sameFiles(m, n));
		if (m.state === 'there') {
			if (m.host === picked) return row(thereText(m), { on: true, body: 'use' });
			if (brought) return row('there: the same directory, by the workspace sync', { on: true });
			if (own && m.alike?.same) {
				return row(`the same repository as on ${m.alike.host}`, { on: true, body: 'use' });
			}
			if (own) return row(thereText(m), { on: true, fixed: false, body: 'use' });
			const other = m.alike?.same === false ? `, not the one on ${m.alike.host}` : '';
			return row(`there is already ${thereText(m)}${other}`, { fixed: false, asks: true });
		}
		if (m.problem && m.connected) return row(`cannot be there: ${m.problem}`);
		if (brought) {
			return row(
				m.connected
					? 'comes with the workspace sync'
					: 'not connected: comes with the workspace sync when it is',
				{ on: true }
			);
		}
		if (m.state === 'waiting') {
			return row('not connected: a directory of this name there will count as the project');
		}
		if (picked) return row('nothing there: clone or copy it there yourself');
		if (own === 'make') {
			const others = making.filter((host) => host !== m.host);
			return row(
				others.length
					? `will be made: a repository of its own, apart from ${machinesText(others)}`
					: 'will be made, with an empty git repository',
				{ on: true, fixed: false, body: 'make' }
			);
		}
		return row('nothing there: clone it there later, or tick it for an empty repository', {
			fixed: false
		});
	});
}

/** What keeps a project from being made, by its machines; '' when nothing does. */
export function projectRowsProblem(rows: ProjectRow[]): string {
	const asks = rows.filter((r) => r.asks).map((r) => r.host);
	if (asks.length) return `Say whether what ${machinesText(asks)} has is this project.`;
	return rows.some((r) => r.body) ? '' : 'A machine that is connected has to have it.';
}

/** How a project that is listed stands on a machine, for its Settings. */
export function projectLine(m: ProjectMachine): { text: string; tone: 'fine' | 'wrong' | 'quiet' } {
	if (m.state === 'there') {
		const other = m.alike?.same === false ? `; not the repository on ${m.alike.host}` : '';
		return { text: `${thereText(m)}${other}`, tone: other ? 'wrong' : 'fine' };
	}
	if (m.state === 'waiting') {
		return { text: m.connected ? (m.problem ?? '') : 'not connected', tone: 'quiet' };
	}
	return { text: 'nothing there: no session starts in it on this machine', tone: 'quiet' };
}
