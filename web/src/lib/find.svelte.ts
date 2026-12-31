// Finding a word in the chat of one session, all of it: earlier parts are
// loaded as the search goes back. What it is in (a prompt, an answer, a
// step's command or what it printed) opens where it stands.

import { tick } from 'svelte';
import type { Exchange, Item } from './api/types';
import type { Convo } from './components/session/convo.svelte';
import { plainText } from './outcome';

export type Where = 'You' | 'Claude' | 'Steps' | 'Output';
export const PLACES: Where[] = ['You', 'Claude', 'Steps', 'Output'];
export type Hit = {
	key: string;
	at: number;
	/** The element it is in: `it-<item>`, else `ex-<exchange>`. */
	ex: number;
	item: number | null;
	where: Where;
	/** How often it is there. */
	times: number;
	/** The text around the first: before, the word, after. */
	around: [string, string, string];
};

const html = (text: string) =>
	new DOMParser().parseFromString(text, 'text/html').body.textContent ?? '';

/** Frames a place gets to stand still. */
const SETTLE = 60;

type Text = { item: Item | null; where: Where; low: string; text: string };
/** What an exchange says, kept: every letter typed asks again. */
const kept = new WeakMap<Exchange, Text[]>();

function texts(ex: Exchange): Text[] {
	const had = kept.get(ex);
	if (had) return had;
	const out: Text[] = [];
	const add = (item: Item | null, where: Where, text: string) =>
		text && out.push({ item, where, text, low: text.toLowerCase() });
	add(null, 'You', ex.prompt ?? '');
	for (const i of ex.items) {
		if (i.kind === 'message' || i.kind === 'reply') add(i, 'Claude', html(i.html));
		else if (i.kind === 'tool') {
			add(i, 'Steps', [i.description, i.command ?? i.summary].filter(Boolean).join('\n'));
			add(i, 'Output', plainText(i.output ?? ''));
		}
	}
	kept.set(ex, out);
	return out;
}

class Find {
	open = $state(false);
	text = $state('');
	/** The hit the page is at, counted from the newest. */
	n = $state(0);
	/** Its item, to be opened where it is folded. */
	item = $state<number | null>(null);
	loading = $state(false);
	/** Where to look; none picked is everywhere. */
	only = $state<Where | null>(null);

	#word = $derived(this.text.trim().toLowerCase());

	/** Every place the word is in, the newest first. */
	everywhere(convo: Convo): Hit[] {
		const word = this.#word;
		if (word.length < 2) return [];
		const out: Hit[] = [];
		for (const ex of convo.exchanges)
			for (const { item, where, text, low } of texts(ex)) {
				const i = low.indexOf(word);
				if (i < 0) continue;
				const from = Math.max(0, i - 50);
				out.push({
					key: `${ex.id}-${item?.id ?? 'p'}-${where}`,
					at: item?.at ?? ex.at,
					ex: ex.id,
					item: item?.id ?? null,
					where,
					times: low.split(word).length - 1,
					around: [
						(from ? '…' : '') + text.slice(from, i).replace(/\s+/g, ' '),
						text.slice(i, i + word.length),
						text.slice(i + word.length, i + word.length + 90).replace(/\s+/g, ' ')
					]
				});
			}
		return out.reverse();
	}
	hits(convo: Convo): Hit[] {
		const all = this.everywhere(convo);
		return this.only ? all.filter((h) => h.where === this.only) : all;
	}

	show() {
		this.open = true;
		void tick().then(() => {
			const field = document.querySelector<HTMLInputElement>('[data-testid=find] input');
			field?.focus();
			field?.select();
		});
	}
	close() {
		this.open = false;
		this.item = null;
		this.only = null;
		CSS.highlights?.delete('chat-find');
		CSS.highlights?.delete('chat-found');
	}

	async go(hit: Hit | undefined) {
		if (!hit) return;
		this.item = hit.item;
		await tick();
		await new Promise((done) => setTimeout(done, 40));
		const el = document.getElementById(hit.item === null ? `ex-${hit.ex}` : `it-${hit.item}`);
		if (!el) return;
		const inside = (hit.where === 'Output' && el.querySelector('[data-testid=output]')) || el;
		const range = this.#ranges(inside)[0];
		const scroller = el.closest('[data-chat-scroller]');
		// NOTE: an answer that is folded has the word below its edge
		const at = range?.getBoundingClientRect();
		// NOTE: in something folded it has no place
		if (at?.height && scroller) {
			const box = scroller.getBoundingClientRect();
			scroller.scrollTop += at.top - box.top - box.height * 0.4;
		} else el.scrollIntoView({ block: 'center' });
		this.mark();
		if (range && 'highlights' in CSS) CSS.highlights.set('chat-found', new Highlight(range));
	}

	#ranges(root: Element): Range[] {
		const word = this.#word;
		const out: Range[] = [];
		if (word.length < 2) return out;
		const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
		for (let node = walker.nextNode(); node; node = walker.nextNode()) {
			const low = (node.textContent ?? '').toLowerCase();
			for (let i = low.indexOf(word); i >= 0; i = low.indexOf(word, i + word.length)) {
				const range = new Range();
				range.setStart(node, i);
				range.setEnd(node, i + word.length);
				out.push(range);
			}
		}
		return out;
	}

	/**
	 * Goes to what was said at a moment, as a copied link has it.
	 *
	 * @param at - When it was: a prompt's time or an answer's.
	 */
	async to(convo: Convo, at: number) {
		if ((convo.exchanges[0]?.at ?? 0) > at) await convo.reach(at);
		const ex = convo.exchanges.findLast((e) => e.at <= at);
		if (!ex) return;
		const item = ex.items.find((i) => i.at === at && (i.kind === 'reply' || i.kind === 'message'));
		// NOTE: what is above it still finds its height: pictures, coloured code
		for (let still = 0, n = 0; still < 6 && n < SETTLE; n++) {
			await new Promise(requestAnimationFrame);
			const el = document.getElementById(item ? `it-${item.id}` : `ex-${ex.id}`);
			const scroller = el?.closest('[data-chat-scroller]');
			if (!el || !scroller) continue;
			const top = scroller.scrollTop;
			scroller.scrollTop +=
				el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 12;
			still = Math.abs(scroller.scrollTop - top) < 1 ? still + 1 : 0;
		}
	}

	/**
	 * Goes to a step, unfolded and open where it stands.
	 *
	 * @param id - The step's item, in a part of the chat that is loaded.
	 */
	async step(id: number) {
		this.item = id;
		await tick();
		await new Promise((done) => setTimeout(done, 40));
		document.getElementById(`it-${id}`)?.scrollIntoView({ block: 'center' });
	}

	/** Colours the word everywhere it shows. */
	mark() {
		if (!('highlights' in CSS)) return;
		const root = document.querySelector('[data-chat]');
		CSS.highlights.delete('chat-find');
		if (root) CSS.highlights.set('chat-find', new Highlight(...this.#ranges(root)));
	}

	/** Loads what came before, a page at a time, until all of it is here. */
	async all(convo: Convo) {
		if (this.loading) return;
		this.loading = true;
		try {
			// NOTE: a load that failed brings nothing, and is not tried for ever
			for (let had = -1; this.open && convo.more && convo.exchanges.length > had;) {
				had = convo.exchanges.length;
				await convo.reach(null);
			}
		} finally {
			this.loading = false;
		}
	}
}
export const find = new Find();

/**
 * What is on its way into the message field: a quote, a prompt used again.
 * Without a field on the page nothing is taken: the next session's would
 * have it.
 */
class Compose {
	/** The session whose field is on the page. */
	to = $state<string | null>(null);
	text = $state('');
	/** The field is to take the focus. */
	wanted = $state(false);
	/** The worktree (`host:path`) whose remarks are to go now, without the text in the field. */
	review = $state<string | null>(null);

	/** @returns Takes the field away again. */
	field(session: string): () => void {
		this.to = session;
		return () => {
			if (this.to !== session) return;
			this.to = this.review = null;
			this.text = '';
			this.wanted = false;
		};
	}
	/** Why nothing can be put there; null when it can. */
	get why(): string | null {
		return this.to ? null : 'This session takes no messages from here';
	}
	add(text: string) {
		if (this.to) this.text = text;
	}
	focus() {
		if (this.to) this.wanted = true;
	}
	sendReview(name: string) {
		if (this.to) this.review = name;
	}
}
export const compose = new Compose();
