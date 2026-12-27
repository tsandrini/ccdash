// Workspaces as the hub's rows have them: names and identifiers, the paths
// New workspace walks through, how one stands on a machine and what can be
// done about it, and what a deletion would take, in words.

import type {
	Below,
	DirectoryFacts,
	MachineChoice,
	WorkspaceCard,
	WorkspaceMachine,
	WorkspaceStakes
} from './api/types';
import { plural } from './format.ts';
import { filesLabel, type FilesLabel } from './machine-files.ts';
import { PROJECT_NAME } from './project-registry.ts';

/** `name` in the directory `dir`, both as they are typed. */
export function joinDir(dir: string, name: string): string {
	const at = dir.replace(/\/+$/, '');
	return `${at}/${name}`;
}

/** The directory `dir` lies in; null for `~`, the root of a file system
 * and a name alone, which say nothing about what is above them. */
export function parentDir(dir: string): string | null {
	const at = dir.replace(/\/+$/, '');
	const cut = at.lastIndexOf('/');
	if (cut < 0) return null;
	const above = at.slice(0, cut);
	if (above === '') return at === '' ? null : '/';
	return /^[A-Za-z]:$/.test(above) ? `${above}/` : above;
}

/** The last component of a path. */
export const lastOf = (dir: string): string =>
	dir
		.replace(/[/\\]+$/, '')
		.split(/[/\\]/)
		.at(-1) ?? '';

/** Whether the workspace of `m` is on its machine. */
const has = (m: WorkspaceMachine): boolean => m.state === 'in_use' || m.state === 'arriving';

/** Where a new workspace on `host` is offered: beside the ones it has,
 * else where the others usually are, else under the home. */
export function besideOthers(cards: WorkspaceCard[], host: string): string {
	for (const card of cards) {
		if (card.archived_at !== null) continue;
		const at = card.machines.find((m) => m.host === host && has(m));
		// NOTE: a usual place under a machine's workspace root is no path to type
		const dir = /^(~|\/|[A-Za-z]:)/.test(card.usual) ? card.usual : at?.path;
		const above = at && dir ? parentDir(dir) : null;
		if (above) return above;
	}
	const usual = cards.find((c) => c.archived_at === null && c.usual.startsWith('~/'))?.usual;
	return (usual && parentDir(usual)) ?? '~';
}

/** The machine a directory is looked for on at first: the one this device
 * sits on, else the first that has a workspace, else the first there is. */
export function firstHost(hosts: string[], here: string | null, cards: WorkspaceCard[]): string {
	if (here && hosts.includes(here)) return here;
	const any = (host: string) =>
		cards.some((c) => c.machines.some((m) => m.host === host && has(m)));
	return hosts.find(any) ?? hosts[0] ?? '';
}

/** How long a workspace's name may be, in characters (as the hub). */
const MAX_NAME = 60;

/** Why `text` is taken, by an identifier or a name; '' when it is free.
 * As the hub: what differs in case alone is the same. */
function taken(text: string, cards: WorkspaceCard[], own: string): string {
	const is = (other: string) => other.toLowerCase() === text.toLowerCase();
	const by = cards.find((c) => c.id !== own && (is(c.id) || is(c.name)));
	if (!by) return '';
	return by.archived_at === null
		? `There is a workspace ${by.name} already.`
		: `${by.name} is an archived workspace: restore it instead.`;
}

/** What stands in the way of the name `typed`; '' when nothing does.
 *
 * @param typed - the field's text; blanks around it do not count
 * @param cards - every workspace, archived ones too
 * @param own - the identifier of the one that is being renamed
 */
export function nameProblem(typed: string, cards: WorkspaceCard[], own = ''): string {
	const name = typed.trim();
	if (!name) return 'A workspace needs a name.';
	if ([...name].length > MAX_NAME) return `A name has ${MAX_NAME} characters at most.`;
	return taken(name, cards, own);
}

/** What stands in the way of the identifier `typed`; '' when nothing does. */
export function identifierProblem(typed: string, cards: WorkspaceCard[]): string {
	const id = typed.trim();
	if (!PROJECT_NAME.test(id)) {
		return "Letters, digits, '.', '_' and '-', not starting with '.' or '-'.";
	}
	return taken(id, cards, '');
}

/** Why the directory `name` can be no workspace: it is identified by that
 * name, on every machine. '' when it can.
 *
 * @example
 * directoryProblem('Moje projekty', []) // 'A workspace is identified by its directory's name, …'
 */
export function directoryProblem(name: string, cards: WorkspaceCard[]): string {
	if (!PROJECT_NAME.test(name)) {
		return `A workspace is identified by its directory's name, and “${name}” can be no identifier. Rename the directory first: letters, digits, '.', '_' and '-'.`;
	}
	return taken(name, cards, '');
}

/** Where the workspace `id` would be, when `dir` was picked for it: `dir`
 * itself where it is called so, else a directory of that name in it. */
export const placeIn = (dir: string, id: string): string =>
	lastOf(dir) === id ? dir : joinDir(dir, id);

/** An identifier made of a name: the text itself where it can be one, else in small letters with a dash for the rest. '' when
 * nothing of it can be kept. */
export function identifierOf(text: string): string {
	const name = text.trim();
	if (PROJECT_NAME.test(name)) return name;
	return name
		.normalize('NFKD')
		.replace(/\p{M}/gu, '')
		.toLowerCase()
		.replace(/[^a-z0-9._]+/g, '-')
		.replace(/^[-._]+|[-._]+$/g, '')
		.slice(0, 100);
}

/** The directories offered as projects when a workspace is made of a
 * directory: its git repositories. */
export const likelyProjects = (directories: Below[]): string[] =>
	directories.filter((d) => d.git).map((d) => d.name);

/** What a machine has in a directory: "3 directories, 2 with git". */
export function insideText(directories: Below[], more = false): string {
	if (!directories.length) return 'no directories in it';
	const git = directories.filter((d) => d.git).length;
	const all = `${plural(directories.length, 'directory', 'directories')}${more ? ' and more' : ''}`;
	if (!git) return all;
	return git === directories.length
		? `${plural(git, 'git repository', 'git repositories')}`
		: `${all}, ${git} with git`;
}

/** [`insideText`] of what a machine said, and what its names keep out. */
export function factsText(facts: DirectoryFacts): string {
	const inside = insideText(facts.directories, facts.more);
	const out = facts.unfit ?? 0;
	return out ? `${inside}, ${out} left out: a space or another sign in the name` : inside;
}

/** How much a directory that was found has of the workspace's on another
 * machine; '' where there is nothing to compare it with. */
export function commonText(m: WorkspaceMachine): string {
	const c = m.in_common;
	if (!c) return '';
	const n = c.shared === 0 ? 'none' : c.shared === c.of ? 'all' : c.shared;
	return `${n} of ${c.host}'s ${c.of} in it`;
}

/** Whether `m` is a directory the owner is asked about. */
export const isQuestion = (m: WorkspaceMachine): boolean => m.state === 'found' && !m.problem;

/** What can be done about a workspace on a machine. */
export type MachineAct = 'use' | 'make' | 'pick' | 'leave_out' | 'ask';

/** What is said of a machine at once; `pick` asks where first. */
export type MachineSay = Exclude<MachineAct, 'pick'>;

/** What a dialog says before a machine does something about a workspace. */
export type MachineConfirm = {
	title: string;
	/** What follows from it, a line each. */
	lines: string[];
	/** What its button says. */
	button: string;
};

/**
 * What confirming an action on a machine means, in words.
 *
 * @param act - what the machine is to do
 * @param m - the machine as the hub's list has it
 * @param name - what the workspace is called
 */
export function machineConfirm(act: MachineSay, m: WorkspaceMachine, name: string): MachineConfirm {
	const at = m.path ?? 'its directory';
	switch (act) {
		case 'use':
			return {
				title: `Use the directory on ${m.host} as ${name}?`,
				lines: [
					`${at} is ${name} on ${m.host} from then on${m.facts ? `: ${factsText(m.facts)}` : ''}.`,
					`Sessions in it get the notes of ${name} and write into them. Past ones that ran there become its own.`,
					`ccdash writes the instructions and skills of ${name} into its .claude directory. No file it did not write is touched.`
				],
				button: 'Use it'
			};
		case 'make':
			return {
				title: `Make ${name} on ${m.host}?`,
				lines: [
					m.connected
						? `${m.host} makes the directory ${at}.`
						: `${m.host} makes the directory ${at} when it connects, unless something is there by then.`,
					`Sessions in it share the notes of ${name}.`
				],
				button: m.connected ? 'Make it' : 'Make it when it connects'
			};
		case 'leave_out':
			return {
				title: `Leave ${name} off ${m.host}?`,
				lines: [
					...(m.state === 'in_use' || m.state === 'missing' || m.state === 'arriving'
						? [
								`Sessions on ${m.host} get no notes of ${name} any more and can write none. Past ones stay in it.`
							]
						: [`${m.host} is not asked about ${name} any more.`]),
					'No directory is deleted: what is there stays, for you to clean up.',
					'You can take it back here at any time.'
				],
				button: 'Leave it off'
			};
		case 'ask':
			return m.state === 'to_make'
				? {
						title: `Do not make ${name} on ${m.host}?`,
						lines: [
							`Nothing is made when ${m.host} connects. If a directory is there, you are asked about it.`
						],
						button: 'Do not make it'
					}
				: {
						title: `Bring ${name} back to ${m.host}?`,
						lines: [
							`ccdash looks at ${m.host} again. What it finds, you are asked about.`,
							'A directory the workspace sync carries is used at once: it is the same one as on your other machines.'
						],
						button: 'Bring it back'
					};
	}
}

/** How a workspace stands on a machine: one line, how it is meant, and what
 * can be done about it, the likeliest first. */
export type MachineLine = {
	text: string;
	tone: 'fine' | 'asks' | 'wrong' | 'quiet';
	acts: MachineAct[];
};

/** @param m - the machine as the hub's list has it */
export function machineLine(m: WorkspaceMachine): MachineLine {
	const inside = m.facts ? factsText(m.facts) : '';
	switch (m.state) {
		case 'in_use':
			if (!m.connected) return { text: 'not connected', tone: 'quiet', acts: ['leave_out'] };
			return {
				text: m.problem ? `it did not say: ${m.problem}` : inside,
				tone: 'fine',
				acts: ['leave_out']
			};
		case 'arriving':
			return { text: 'on its way with the workspace sync', tone: 'quiet', acts: ['leave_out'] };
		case 'missing':
			return {
				text: 'the directory is gone from there',
				tone: 'wrong',
				acts: ['pick', 'make', 'leave_out']
			};
		case 'found':
			if (m.problem) {
				return { text: `cannot be it: ${m.problem}`, tone: 'quiet', acts: ['pick', 'leave_out'] };
			}
			return {
				text: ['there is a directory', inside, commonText(m)].filter(Boolean).join(' · '),
				tone: 'asks',
				acts: ['use', 'pick', 'leave_out']
			};
		case 'not_there':
			return {
				text: m.problem ? `cannot be there: ${m.problem}` : 'nothing there',
				tone: 'quiet',
				acts: m.problem ? ['pick', 'leave_out'] : ['make', 'pick', 'leave_out']
			};
		case 'to_make':
			return {
				text: m.problem ?? 'made when it connects, unless something is there',
				tone: m.problem ? 'wrong' : 'quiet',
				acts: ['ask']
			};
		case 'waiting':
			return {
				text: m.connected ? (m.problem ?? '') : 'not connected: looked at when it is',
				tone: 'quiet',
				acts: m.connected ? [] : ['make', 'leave_out']
			};
		case 'left_out':
			return { text: 'not on this machine', tone: 'quiet', acts: ['ask'] };
	}
}

/** What the owner said of a machine in New workspace; `skip`: nothing is to
 * be done there, and it is asked about when something turns up. */
export type Said = MachineChoice | 'skip';

/** A machine in New workspace. */
export type NewRow = {
	host: string;
	path: string | null;
	/** It is to have the workspace. */
	on: boolean;
	/** There is nothing to choose. */
	fixed: boolean;
	/** There is a directory, and nobody said yet whether it is to be it. */
	asks: boolean;
	/** Another directory of it can be picked. */
	connected: boolean;
	text: string;
	/** Whether the workspace sync carries its files. */
	files: FilesLabel | null;
	/** What the hub is told; none where nothing is said of it. */
	body: MachineChoice | null;
	/** What ticking the row says, and what unticking does. */
	tick: Said;
	untick: Said;
};

/** The machines of New workspace, with what each is going to do.
 *
 * @param machines - as the hub's check has them
 * @param picked - the machine an existing directory was picked on; '' for a
 *   new directory, which every machine makes unless it is unticked
 * @param on - the machine the directory is typed on
 * @param said - what the owner said, by machine
 */
export function newRows(
	machines: WorkspaceMachine[],
	picked: string,
	on: string,
	said: Record<string, Said>
): NewRow[] {
	const unit = machines.find((m) => m.host === on)?.sync?.unit ?? null;
	return machines.map((m) => {
		const say = said[m.host];
		const choice = say === 'skip' ? null : (say ?? null);
		const row = (text: string, rest: Partial<NewRow> = {}): NewRow => ({
			host: m.host,
			path: m.path,
			on: false,
			fixed: true,
			asks: false,
			connected: m.connected,
			text,
			files: filesLabel(m),
			body: null,
			tick: { do: 'use' },
			untick: 'skip',
			...rest
		});
		if (choice?.path) {
			const gone: Said = m.state === 'found' ? { do: 'leave_out' } : 'skip';
			return row(choice.do === 'make' ? 'will be made' : 'another directory', {
				path: choice.path,
				on: true,
				fixed: false,
				body: choice,
				untick: gone
			});
		}
		// NOTE: the sync has it as the same directory: nobody has to say so
		const same = m.host !== on && unit !== null && m.sync?.unit === unit;
		const inside = m.facts ? factsText(m.facts) : '';
		switch (m.state) {
			case 'found':
				if (m.problem) return row(`cannot be it: ${m.problem}`);
				if (m.host === picked) return row(inside, { on: true, body: { do: 'use' } });
				if (same) return row('there, and the same directory by the workspace sync', { on: true });
				return row(`already there: ${[inside, commonText(m)].filter(Boolean).join(', ')}`, {
					on: choice?.do === 'use',
					fixed: false,
					asks: !choice,
					body: choice,
					untick: { do: 'leave_out' }
				});
			case 'not_there': {
				if (m.problem) return row(`cannot be there: ${m.problem}`);
				if (m.host === picked) return row('there is no such directory');
				if (same && picked) return row('comes with the workspace sync', { on: true });
				const make = say === undefined ? !picked : choice?.do === 'make';
				return row(make ? 'will be made' : 'nothing there', {
					on: make,
					fixed: false,
					body: make ? { do: 'make' } : null,
					tick: { do: 'make' }
				});
			}
			default: {
				if (m.connected) return row(m.problem ?? 'cannot be asked');
				if (same && picked)
					return row('not connected: comes with the workspace sync', { on: true });
				const make = say === undefined ? !picked : choice?.do === 'make';
				return row(
					make
						? 'not connected: made when it is, unless something is there'
						: 'not connected: looked at when it is',
					{
						on: make,
						fixed: false,
						body: make ? { do: 'make' } : null,
						tick: { do: 'make' }
					}
				);
			}
		}
	});
}

/** What keeps New workspace from being made, by its machines: '' when one
 * that is connected will have it and no directory waits for a word. */
export function rowsProblem(rows: NewRow[], machines: WorkspaceMachine[]): string {
	const asks = rows.filter((r) => r.asks).map((r) => r.host);
	if (asks.length) {
		return `Say whether the directory on ${asks.join(' and ')} is this workspace.`;
	}
	const connected = (host: string) => machines.some((m) => m.host === host && m.connected);
	return rows.some((r) => r.body && r.body.do !== 'leave_out' && connected(r.host))
		? ''
		: 'A machine that is connected has to have it.';
}

const KINDS: [string, string, string][] = [
	['memory', 'memory', 'memories'],
	['issue', 'issue', 'issues'],
	['doc', 'document', 'documents'],
	['progress', 'progress entry', 'progress entries'],
	['report', 'report', 'reports']
];

/** What the hub keeps of a workspace, as a figure and its word; nothing
 * for what there is none of. */
export function stakeRows(stakes: WorkspaceStakes): { n: number; what: string }[] {
	const rows: [number, string, string][] = [
		[stakes.projects, 'project', 'projects'],
		...KINDS.map(([kind, one, many]): [number, string, string] => [
			stakes.notes[kind] ?? 0,
			one,
			many
		]),
		[stakes.harness, 'instruction or skill', 'instructions and skills'],
		[stakes.settings, 'setting', 'settings']
	];
	return rows.filter(([n]) => n > 0).map(([n, one, many]) => ({ n, what: n === 1 ? one : many }));
}

/** The hub's reason as a sentence of its own. */
export const sentence = (text: string): string =>
	text ? `${text[0].toUpperCase()}${text.slice(1).replace(/\.$/, '')}.` : '';
