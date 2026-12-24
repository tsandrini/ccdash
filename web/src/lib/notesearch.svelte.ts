// The search over every note. The Projects page, the command palette and
// the graph are all this: full text on the hub (titles, summaries and
// bodies, by word prefix), a kind (the buttons, or `kind:issue` in the
// text), the retired notes, an order, and a page of the answer.

import { untrack } from 'svelte';
import { fetchNotes, type NotesQuery } from './api/index';
import type { Hit, NoteKind, Page } from './api/types';
import { pageQuery } from './list';
import { Paged } from './paged.svelte';

/** An order of the hub's (`knowledge::lists::NOTES`). */
export type Sort = 'relevance' | 'updated' | 'recalls';

export const SORTS: { id: Sort; label: string }[] = [
	{ id: 'relevance', label: 'Best match' },
	{ id: 'updated', label: 'Newest' },
	{ id: 'recalls', label: 'Most recalled' }
];

const WAIT_MS = 250;
const KIND_PREFIX = /^kind:(\w+)\s*/;

export type SearchInput = {
	text: string;
	/** Workspaces as the API takes them; none is all of them. */
	workspace?: string;
	/** False keeps it quiet (a closed palette). */
	enabled?: boolean;
};

type Asked = NotesQuery & { kind?: string; limit: number };

export class NoteSearch {
	kind = $state<NoteKind | ''>('');
	sort = $state<Sort>('relevance');
	retired = $state(true);
	/** The page, from one: the first again after any change of the search. */
	page = $state(1);
	size = $state(0);
	readonly #list: Paged<Page<Hit>, Asked>;

	/**
	 * Create it while a component initialises: it searches for as long as
	 * that component lives.
	 *
	 * @param read - What to search for.
	 * @param size - Notes of a page.
	 */
	constructor(read: () => SearchInput, size: number) {
		this.size = size;
		// NOTE: before the list's own effect, so a changed search asks for its first page at once
		$effect(() => {
			const { text, workspace } = read();
			void [text, workspace, this.kind, this.sort, this.retired];
			untrack(() => (this.page = 1));
		});
		this.#list = new Paged<Page<Hit>, Asked>({
			read: () => {
				const { text, workspace, enabled = true } = read();
				const typed = text.trim();
				if (!enabled || (!typed && !this.kind)) return null;
				const prefix = typed.match(KIND_PREFIX);
				return {
					...pageQuery(this.page, this.size),
					q: (prefix ? typed.slice(prefix[0].length) : typed) || undefined,
					kind: prefix?.[1] ?? (this.kind || undefined),
					workspace,
					status: this.retired ? 'active,stale,archived,superseded' : 'active,stale',
					order_by: this.sort
				};
			},
			fetch: fetchNotes,
			key: (hit) => `${hit.workspace}/${hit.slug}`,
			needs: 'notes:read',
			notes: true,
			wait: WAIT_MS
		});
		// NOTE: notes archived elsewhere may leave the last page empty
		$effect(() => {
			const last = Math.max(1, Math.ceil(this.total / this.size));
			if (this.shown && !this.searching && this.page > last) this.page = last;
		});
	}

	/** The notes of the page, in the picked order; null while there is nothing to search for. */
	get shown(): Hit[] | null {
		return this.#list.answer && this.#list.items;
	}

	/** Notes that match, over every page. */
	get total(): number {
		return this.#list.total;
	}

	/** Where the notes shown start among them. */
	get offset(): number {
		return this.#list.answer?.offset ?? 0;
	}

	get searching(): boolean {
		return this.#list.loading;
	}

	/** Why the last search failed; '' when it did not. */
	get error(): string {
		return this.#list.error;
	}

	/** Every note that matches, `limit` at most. */
	all(limit: number): Promise<Hit[]> {
		return this.#list.all(limit);
	}
}
