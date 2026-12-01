// A page's view (its search, filters, sorting, page) kept where a reload,
// a link and a return through the sidebar all find it again: in the URL's
// query, and per page in sessionStorage for an arrival without a query.
// Made in a component's script; `value` is state, so binding to its fields
// is all a page does.
import { untrack } from 'svelte';
import { browser } from '$app/env';
import { goto } from '$app/navigation';
import { decodeView, encodeView, mentionsView, type View } from './view.js';

const KEY = 'ccdash.view.';

export class ViewState<T extends View> {
	value: T;
	readonly #defaults: T;

	/**
	 * @param name - What the view is of; one per page.
	 * @param defaults - The view of a first visit: every key with its type.
	 */
	constructor(name: string, defaults: T) {
		this.#defaults = defaults;
		const stored = browser ? (sessionStorage.getItem(KEY + name) ?? '') : '';
		const query = browser ? location.search.slice(1) : '';
		// NOTE: a link that says something wins over what was left behind
		this.value = $state(decodeView(mentionsView(query, defaults) ? query : stored, defaults));

		$effect(() => {
			const next = encodeView($state.snapshot(this.value) as T, defaults);
			if (!browser) return;
			sessionStorage.setItem(KEY + name, next);
			untrack(() => write(next, defaults));
		});
	}

	/** Whether anything differs from a first visit. */
	get changed(): boolean {
		return encodeView($state.snapshot(this.value) as T, this.#defaults) !== '';
	}

	/** Back to the view of a first visit. */
	reset(): void {
		Object.assign(this.value, decodeView('', this.#defaults));
	}
}

/** Puts the view into the address bar without a navigation; the query's
 * other keys (a range, a tab) stay as they are. */
function write(query: string, defaults: View): void {
	const others = [...new URLSearchParams(location.search)].filter(([key]) => !(key in defaults));
	const search = new URLSearchParams([...others, ...new URLSearchParams(query)]).toString();
	if (location.search.slice(1) === search) return;
	// NOTE: a write that a newer one overtakes rejects ("navigation aborted")
	goto(location.pathname + (search ? `?${search}` : '') + location.hash, {
		replace: true,
		shallow: true
	}).catch(() => {});
}
