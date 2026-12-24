// One list of the hub, read a page at a time: asked again when the
// question changes, the answer to an older question dropped, read again
// quietly when what it shows changed on the hub or the link to it came
// back. A table shows the page its question names; a feed shows its first
// page and `more()`.

import { untrack } from 'svelte';
import { access } from './access.svelte';
import { background, Unauthorized } from './api/client';
import type { Page, Permission } from './api/types';
import { joined, type ListQuery } from './list';
import { live } from './live/store.svelte';

/** Rows of one request at most (`list::MAX_LIMIT` on the hub). */
const MOST = 1000;
/** How long after a change of notes the list is read again: one read for a burst of writes. */
const SETTLE_MS = 500;

/** A question: the route's own filters beside what every list takes. */
export type Asked = ListQuery & { limit: number; workspace?: string };

type Row<A extends Page<unknown>> = A['items'][number];

export type PagedOptions<A extends Page<unknown>, Q extends Asked> = {
	/** What to ask; null for nothing (a closed dialog, an empty search). */
	read: () => Q | null;
	fetch: (asked: Q) => Promise<A>;
	/** What tells a row from the others. */
	key: (row: Row<A>) => string;
	/** What a token needs to be asked for it at all. */
	needs?: Permission;
	/** The rows are notes: read again when those of the asked workspaces change. */
	notes?: boolean;
	/** How long (ms) a changed search waits for the next key. */
	wait?: number;
};

export class Paged<A extends Page<unknown>, Q extends Asked = Asked> {
	/** The rows read: one page, and what `more()` added. */
	items = $state.raw<Row<A>[]>([]);
	/** The last answer, for its total and what it says beside the rows; null before the first. */
	answer = $state.raw<A | null>(null);
	/** The answer to the question as it is now is on its way. */
	loading = $state(false);
	/** `more()` is on its way. */
	adding = $state(false);
	/** Why the last read failed; '' when it did not. */
	error = $state('');
	/** Rows that match, over every page. */
	readonly total = $derived(this.answer?.total ?? 0);
	/** Rows of it not read yet, for a feed. */
	readonly left = $derived(Math.max(0, this.total - this.items.length));

	readonly #options: PagedOptions<A, Q>;
	#asked: Q | null = null;
	#question = '';
	/** The last request; an answer to an earlier one is dropped. */
	#last = 0;
	#starting: ReturnType<typeof setTimeout> | undefined;
	#settling: ReturnType<typeof setTimeout> | undefined;
	/** The request of a `reload()` on its way, 0 for none. */
	#reloading = 0;

	/** Create it while a component initialises: it reads for as long as
	 * that component lives. */
	constructor(options: PagedOptions<A, Q>) {
		this.#options = options;
		$effect(() => {
			const { needs, read } = options;
			const asked = !needs || access.can(needs) ? read() : null;
			// NOTE: a token that reads no sessions gets no stream, so nothing is ever ready for it
			const ready = live.ready || (access.me !== null && !access.can('sessions:read'));
			if (ready) untrack(() => this.#ask(asked));
		});
		if (options.notes) {
			let seen = untrack(() => live.notes.n);
			$effect(() => {
				const { n, workspace } = live.notes;
				if (n === seen) return;
				seen = n;
				const of = untrack(() => this.#asked?.workspace);
				if (!of || of.split(',').includes(workspace)) this.#settle();
			});
		}
		let up = untrack(() => live.conn.kind === 'live');
		$effect(() => {
			const now = live.conn.kind === 'live';
			// NOTE: what changed while the link was away was never told
			if (now && !up) this.#settle();
			up = now;
		});
		$effect(() => () => this.#stop());
	}

	#stop(): void {
		this.#last++;
		clearTimeout(this.#starting);
		clearTimeout(this.#settling);
		this.#settling = undefined;
	}

	#ask(asked: Q | null): void {
		const question = JSON.stringify(asked);
		if (question === this.#question) return;
		const typed = asked?.q !== this.#asked?.q;
		this.#stop();
		[this.#question, this.#asked] = [question, asked];
		this.adding = false;
		this.loading = asked !== null;
		if (!asked) {
			[this.items, this.answer, this.error] = [[], null, ''];
			return;
		}
		const wait = typed ? (this.#options.wait ?? 0) : 0;
		if (wait) this.#starting = setTimeout(() => void this.#first(asked), wait);
		else void this.#first(asked);
	}

	#first(asked: Q): Promise<void> {
		return this.#run(async () => {
			const answer = await this.#options.fetch(asked);
			return { answer, items: answer.items };
		});
	}

	/** Reads the next rows, if there are any, and puts them after those read. */
	async more(): Promise<void> {
		const asked = this.#asked;
		if (!asked || this.loading || this.adding || !this.left) return;
		this.adding = true;
		const rows = this.items;
		const total = this.total;
		const overtaken = this.#reloading !== 0;
		await this.#run(async () => {
			const answer = await this.#options.fetch({
				...asked,
				offset: (asked.offset ?? 0) + rows.length
			});
			return { answer, items: joined(rows, answer.items, this.#options.key) };
		});
		// NOTE: rows came or went between the pages: what is on hand no longer joins up
		const moved = this.total !== total || this.items.length === rows.length;
		if (asked === this.#asked && !this.error && (overtaken || moved)) this.#settle();
	}

	/** Every row that matches, `limit` at most, whatever page is on hand. */
	async all(limit: number): Promise<Row<A>[]> {
		const asked = this.#asked;
		return asked ? (await this.#options.fetch({ ...asked, limit, offset: 0 })).items : [];
	}

	/**
	 * Reads again all the rows there are, those `more()` added too.
	 *
	 * @param quiet - Nobody waits for it: no activity line.
	 */
	async reload(quiet = false): Promise<void> {
		const asked = this.#asked;
		if (!asked) return;
		// NOTE: what the user waits for goes first, and is as new
		if (this.loading || this.adding) return this.#settle();
		const read = (part: Partial<Q>) => {
			const get = () => this.#options.fetch({ ...asked, ...part });
			return quiet ? background(get) : get();
		};
		const many = Math.max(asked.limit, this.items.length);
		const request = (this.#reloading = this.#last + 1);
		await this.#run(async () => {
			const start = asked.offset ?? 0;
			let answer = await read({ limit: Math.min(many, MOST) } as Partial<Q>);
			let items: Row<A>[] = answer.items;
			while (items.length < many && start + items.length < answer.total) {
				const limit = Math.min(many - items.length, MOST);
				answer = await read({ limit, offset: start + items.length } as Partial<Q>);
				if (!answer.items.length) break;
				items = joined(items, answer.items, this.#options.key);
			}
			return { answer, items };
		});
		if (this.#reloading === request) this.#reloading = 0;
	}

	/** Reads again once the changes stop coming in for a moment. */
	#settle(): void {
		// NOTE: one that waits already covers this change too
		this.#settling ??= setTimeout(() => {
			this.#settling = undefined;
			void this.reload(true);
		}, SETTLE_MS);
	}

	async #run(work: () => Promise<{ answer: A; items: Row<A>[] }>): Promise<void> {
		const request = ++this.#last;
		try {
			const { answer, items } = await work();
			if (request !== this.#last) return;
			[this.answer, this.items, this.error] = [answer, items, ''];
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else if (request === this.#last) this.error = (e as Error).message;
		} finally {
			if (request === this.#last) this.loading = this.adding = false;
		}
	}
}
