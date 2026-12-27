// How the files of a directory get from one machine to another: the
// workspace sync carries them, or each machine has its own. ccdash is the
// same with and without the sync, notes and sessions are shared either way;
// so the forms that make something on several machines say it per machine.

import type { MachineSync } from './api/types';

/** A machine, as far as its files go. */
export type FilesOn = { host: string; sync: MachineSync | null };

/** What a machine's row says of its files. */
export type FilesLabel = {
	/** The workspace sync carries them. */
	synced: boolean;
	text: string;
	/** Why they do not travel; '' where they do. */
	why: string;
};

/** @returns none where the hub does not sync at all: the text over the list says so */
export function filesLabel(m: FilesOn): FilesLabel | null {
	if (!m.sync) return null;
	return m.sync.unit
		? { synced: true, text: 'synced', why: '' }
		: { synced: false, text: 'own files', why: m.sync.why ?? '' };
}

/** Whether the sync has the directory on both machines as one. */
export const sameFiles = (a: FilesOn, b: FilesOn): boolean =>
	Boolean(a.sync?.unit) && a.sync?.unit === b.sync?.unit;

const listFmt = new Intl.ListFormat('en-GB', { style: 'long', type: 'conjunction' });

/** Machines as a phrase: "navi", "navi and desk". */
export const machinesText = (hosts: string[]): string => listFmt.format(hosts);

/**
 * How the files get to the machines, in a sentence or two.
 *
 * @param what - what is made: "workspace", "project"
 * @returns '' for a single machine, which there is nothing to say about
 */
export function filesText(machines: FilesOn[], what: string): string {
	if (machines.length < 2) return '';
	const shared = `Notes, issues and sessions of the ${what} are shared either way.`;
	if (machines.every((m) => !m.sync)) {
		return `The workspace sync is off: every machine has files of its own, which you bring over with git or by hand. ${shared}`;
	}
	const first = machines.find((m) => machines.some((n) => n !== m && sameFiles(m, n)));
	if (!first) {
		return `The workspace sync does not carry it between these machines: each has files of its own, which you bring over with git or by hand. ${shared}`;
	}
	const together = machines.filter((m) => sameFiles(first, m)).map((m) => m.host);
	const alone = machines.filter((m) => !sameFiles(first, m)).map((m) => m.host);
	const kept = `The workspace sync keeps the files on ${machinesText(together)} the same.`;
	if (!alone.length) return kept;
	return `${kept} ${machinesText(alone)} ${alone.length === 1 ? 'has' : 'have'} files of ${alone.length === 1 ? 'its' : 'their'} own. ${shared}`;
}
