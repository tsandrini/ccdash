// Progress entries unfolded in place: the whole entry, read once.

import { Unauthorized } from '#lib/api/client.js';
import { fetchNote } from '#lib/api/index.js';
import type { Entry } from '#lib/api/types.js';
import { live } from '#lib/live/store.svelte.js';

export class EntryReader {
	#ws: () => string;
	open = $state<Record<string, boolean>>({});
	/** The entry without the title it starts with. */
	bodies = $state<Record<string, string>>({});
	failed = $state<Record<string, string>>({});

	constructor(ws: () => string) {
		this.#ws = ws;
	}

	async toggle(e: Entry) {
		this.open[e.slug] = !this.open[e.slug];
		if (!this.open[e.slug] || this.bodies[e.slug] !== undefined) return;
		try {
			const note = await fetchNote(this.#ws(), e.slug);
			this.bodies[e.slug] = without(note.html, e.title);
			delete this.failed[e.slug];
		} catch (err) {
			if (err instanceof Unauthorized) live.needToken = true;
			else this.failed[e.slug] = (err as Error).message;
		}
	}
}

/** Rendered markdown without its first block when that is the title. */
function without(html: string, title: string): string {
	const doc = new DOMParser().parseFromString(html, 'text/html');
	const first = doc.body.firstElementChild;
	const text = first?.textContent?.trim().replace(/^[-*\s]+/, '') ?? '';
	const start = title.replace(/…$/, '').replaceAll('`', '').trim();
	if (!first || !text.startsWith(start) || text.length > 300) return html;
	first.remove();
	return doc.body.innerHTML;
}
