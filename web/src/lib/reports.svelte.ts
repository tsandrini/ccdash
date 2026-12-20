// The reports a Reports table lists, abstracts included, from the hub: read
// when the workspaces or the project asked for change, and again shortly
// after the hub says notes of one of those workspaces changed. The Reports
// page and a project's Reports tab are both this.

import { untrack } from 'svelte';
import { access } from './access.svelte';
import { Unauthorized } from './api/client';
import { fetchReports } from './api/index';
import type { ReportCard } from './api/types';
import { live } from './live/store.svelte';

/** Every status: the table hides the archived ones itself. */
const EVERY_STATUS = 'active,stale,archived,superseded';
/** How long after a change of notes the list is read again: one read for a burst of writes. */
const SETTLE_MS = 500;

export type ReportsWhere = {
	/** Workspaces as the API takes them (comma-separated); none is all of them. */
	workspace?: string;
	/** One project of the workspace; none is all of it. */
	project?: string;
};

export class Reports {
	/** Every report asked for, newest published first; null until the first answer. */
	list = $state.raw<ReportCard[] | null>(null);
	/** Why the last read failed; '' when it did not. */
	error = $state('');
	#asked = 0;
	/** The question the list on hand answers, as `workspace|project`. */
	#answered: string | null = null;
	/** `live.notes.n` when the list was last read. */
	#notesRead = -1;

	/** Create it while a component initialises: it reads for as long as
	 * that component lives. */
	constructor(where: () => ReportsWhere) {
		const question = $derived.by(() => {
			const { workspace = '', project = '' } = where();
			return `${workspace}|${project}`;
		});
		$effect(() => {
			const changed = live.notes;
			const asking = question;
			if (!live.ready || !access.can('notes:read')) return;
			const [workspace, project] = asking.split('|');
			const fresh = asking !== this.#answered;
			if (!fresh) {
				// NOTE: run again for another reason (the access, the link): no note changed
				if (changed.n === this.#notesRead) return;
				// NOTE: another workspace's notes changed: nothing here did
				if (workspace && !workspace.split(',').includes(changed.workspace)) return;
			}
			const timer = setTimeout(
				() => untrack(() => this.#load(asking, workspace || undefined, project || undefined)),
				fresh ? 0 : SETTLE_MS
			);
			return () => clearTimeout(timer);
		});
	}

	async #load(asking: string, workspace: string | undefined, project: string | undefined) {
		const asked = ++this.#asked;
		this.#answered = asking;
		this.#notesRead = live.notes.n;
		try {
			const { reports } = await fetchReports({ workspace, project, status: EVERY_STATUS });
			// NOTE: a slow answer must not replace the one to a newer question
			if (asked !== this.#asked) return;
			this.list = reports;
			this.error = '';
		} catch (e) {
			if (asked !== this.#asked) return;
			if (e instanceof Unauthorized) live.needToken = true;
			else this.error = (e as Error).message;
		}
	}
}
