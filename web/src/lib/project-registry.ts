// Projects as the hub's registry has them: what a directory that is no
// project can become (added, restored), what a session's request for one
// says, and the answers the owner has to it.

import type { Answer, Directory, ProjectAsk, Tombstone } from './api/types';
import type { Choice } from './components/ui/smart-select/choice';

const dayFmt = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short' });
const dayYearFmt = new Intl.DateTimeFormat('en-GB', {
	day: 'numeric',
	month: 'short',
	year: 'numeric'
});

/** The day a project was removed: "12 Dec", with the year once it is not this one. */
export function removedOn(at: number, now: number): string {
	const sameYear = new Date(at).getFullYear() === new Date(now).getFullYear();
	return (sameYear ? dayFmt : dayYearFmt).format(new Date(at));
}

const notesText = (n: number) => `${n} ${n === 1 ? 'note' : 'notes'}`;

/** What a removal left behind, in words: "removed on 12 Dec (14 notes archived then)". */
export function removalText(removedAt: number, notes: number, now: number): string {
	const when = `removed on ${removedOn(removedAt, now)}`;
	return notes ? `${when} (${notesText(notes)} archived then)` : when;
}

/** A session's request as a sentence around the project's name, which
 * the page sets apart: what comes before it and what follows it directly
 * ("Claude wants to add the project", " to ccdash"). `host` is the
 * session's machine, where a new project's directory is made. */
export function requestLine(
	request: { kind: ProjectAsk; removed_at: number | null; notes: number },
	now: number,
	host?: string
): [string, string] {
	if (request.kind === 'add') return ['Claude wants to add the project', ' to ccdash'];
	if (request.kind === 'create') {
		const where = host ? ` on ${host}` : '';
		return [
			'Claude wants to make a new project',
			`${where}: a new directory with an empty git repository`
		];
	}
	const left =
		request.removed_at === null ? '' : `, ${removalText(request.removed_at, request.notes, now)}`;
	return ['Claude wants to restore', left];
}

export type RequestAnswer = {
	label: string;
	answer: Answer;
	/** The one the owner most likely means: drawn as the main button. */
	main: boolean;
};

/** The owner's answers to a request, the refusal last. A restore with no
 * note archived has nothing to bring back or leave. A new project is made
 * by the same two answers a directory is added with. */
export function requestAnswers(kind: ProjectAsk, notes: number): RequestAnswer[] {
	const refuse: RequestAnswer = { label: 'Refuse', answer: { action: 'deny' }, main: false };
	if (kind === 'add' || kind === 'create') {
		const verb = kind === 'add' ? 'Add' : 'Make';
		return [
			{ label: verb, answer: { action: 'allow' }, main: true },
			{ label: `${verb} as private`, answer: { action: 'project', private: true }, main: false },
			refuse
		];
	}
	if (!notes) return [{ label: 'Restore', answer: { action: 'allow' }, main: true }, refuse];
	return [
		{ label: 'Restore with its notes', answer: { action: 'allow' }, main: true },
		{ label: 'Restore without', answer: { action: 'project', notes: false }, main: false },
		refuse
	];
}

/** The directories of a machine New project offers under "Existing
 * directory": those that are no project, a removed one said to be one. */
export function candidates(directories: Directory[], removed: Tombstone[], now: number): Choice[] {
	return directories
		.filter((d) => d.standing !== 'listed')
		.map((d) => {
			const stone = removed.find((r) => r.name === d.name);
			return {
				value: d.name,
				label: d.name,
				hint:
					d.standing === 'removed'
						? stone
							? `${removalText(stone.removed_at, stone.notes, now)}: restore`
							: 'removed: restore'
						: d.git === false
							? 'without git'
							: undefined
			};
		});
}

/** How a name the Projects pages are asked for stands, from what they
 * loaded: a project, a removed one, or neither. */
export function standingOf(
	name: string,
	listed: (string | null)[],
	removed: Tombstone[]
): 'listed' | 'removed' | 'none' {
	if (listed.includes(name)) return 'listed';
	return removed.some((r) => r.name === name) ? 'removed' : 'none';
}

/** One plain directory name, as the hub takes it for a project. */
export const PROJECT_NAME = /^[A-Za-z0-9_][A-Za-z0-9._-]{0,99}$/;
