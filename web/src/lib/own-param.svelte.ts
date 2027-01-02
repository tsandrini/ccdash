// A page's own part of the address. While a page is left, the address is
// the next one's already, and what the page put into the bar above it is
// still drawn once: read from `page.params`, its name would be gone by then,
// and an error there stops the change of page.

import { page } from '$app/state';

/**
 * A parameter of the route, kept as it was last while its page is left.
 *
 * @param name - The parameter's name in the route, `ws` for `[ws]`.
 * @example
 * const ws = ownParam('ws'); // ws.now
 */
export function ownParam(name: keyof typeof page.params): { readonly now: string } {
	let last = '';
	const now = $derived.by(() => {
		last = page.params[name] ?? last;
		return last;
	});
	return {
		get now() {
			return now;
		}
	};
}
