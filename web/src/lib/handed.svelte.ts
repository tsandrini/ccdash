// The commands Claude left for you, as a list to go through: which one is
// at the prompt, which ran and what came of it. Kept by this browser until
// the next answer brings others.

import { browser } from '$app/env';
import { commandsOf, readsAsCommands, runnable } from './commands';
import { setsUp } from './shell-fit';
import type { Ran } from './terminal/track.svelte';

export type State = 'waiting' | 'placed' | 'running' | 'done' | 'failed' | 'skipped';

export type Step = {
	key: string;
	text: string;
	/** The block it is from, and what the answer says above that block. */
	block: number;
	about: string;
	state: State;
	/** What came of it; no code when the shell does not tell. */
	code: number | null;
	ms: number | null;
	output: string;
	/** As you ran it, when you changed it. */
	ran: string | null;
};

const KEY = 'ccdash.handed';
/** Sessions whose list is kept. */
const KEPT = 40;

/** The blocks of commands in an answer, with the words above each. */
export function blocksOf(html: string): { about: string; commands: string[] }[] {
	const doc = new DOMParser().parseFromString(html, 'text/html');
	return [...doc.querySelectorAll('pre code')].flatMap((code) => {
		const lang = code.className.match(/language-(\S+)/)?.[1];
		const text = code.textContent ?? '';
		if (lang ? !runnable(lang) : !readsAsCommands(text)) return [];
		let above = code.closest('pre')!.previousElementSibling;
		// NOTE: a block in a list item: the item's own words are above it
		if (!above) above = code.closest('li')?.querySelector(':scope > p') ?? null;
		const said =
			above && !above.matches('pre, figure, table') ? (above.textContent ?? '').trim() : '';
		const last = said.split(/(?<=[.!?:])\s+/).at(-1) ?? '';
		return [{ about: last.replace(/:$/, '').slice(0, 140), commands: commandsOf(text) }];
	});
}

type Kept = { of: string; steps: Step[]; at: number };

function kept(): Record<string, Kept> {
	if (!browser) return {};
	try {
		return JSON.parse(localStorage.getItem(KEY) ?? '{}');
	} catch {
		return {};
	}
}

/** Two spellings of one command line. */
const same = (a: string, b: string) =>
	a.replace(/\s+/g, ' ').trim() === b.replace(/\s+/g, ' ').trim();
const program = (text: string) => text.trim().split(/\s+/)[0];

export class Handed {
	steps = $state<Step[]>([]);
	/** What they are from: an answer, or a block you pressed Run on. */
	of = $state('');
	#answer = $state('');
	/** To be placed as soon as the shell has its prompt. */
	owed = $state<string | null>(null);
	/** What was sent to the prompt for the placed one (it may be wrapped for bash). */
	sent: string | null = null;
	#session: string;

	constructor(session: string) {
		this.#session = session;
		const had = kept()[session];
		if (had) [this.of, this.steps] = [had.of, had.steps];
		this.#answer = this.of;
	}

	/**
	 * Takes an answer's commands; the same answer again keeps how far you are,
	 * and one without commands leaves what you have not gone through yet.
	 *
	 * @param of - The answer.
	 * @param blocks - Its blocks of commands.
	 */
	take(of: string, blocks: { about: string; commands: string[] }[]) {
		const texts = blocks.flatMap((b) => b.commands);
		if (of === this.#answer && (this.of !== of || texts.length === this.steps.length)) return;
		if (!texts.length && this.of !== of && this.left.length) return void (this.#answer = of);
		// NOTE: an answer that is still being written brings more: what ran stays so
		const had = of === this.of ? this.steps : [];
		this.of = this.#answer = of;
		this.owed = this.sent = null;
		this.steps = blocks.flatMap((b, block) =>
			b.commands.map((text, i): Step => {
				const key = `${block}.${i}`;
				const before = had.find((s) => s.key === key && s.text === text);
				return (
					before ?? {
						key,
						text,
						block,
						about: b.about,
						state: 'waiting',
						code: null,
						ms: null,
						output: '',
						ran: null
					}
				);
			})
		);
		this.#keep();
	}

	/**
	 * Goes through these: from where they are in the list, or in its place.
	 *
	 * @param commands - A block's commands, or one of them.
	 */
	run(commands: string[]) {
		const here = commands.map((c) => this.steps.find((s) => same(s.text, c)));
		if (here.every(Boolean)) {
			this.owed = (here.find((s) => s!.state === 'waiting') ?? here[0])!.key;
			return;
		}
		this.of = 'chat';
		this.sent = null;
		this.steps = commands.map((text, i) => ({
			key: `run.${i}`,
			text,
			block: 0,
			about: '',
			state: 'waiting',
			code: null,
			ms: null,
			output: '',
			ran: null
		}));
		this.owed = this.steps[0]?.key ?? null;
		this.#keep();
	}

	/** A later answer brought none, and you have not begun on these. */
	get old(): boolean {
		return (
			this.of !== 'chat' &&
			this.of !== this.#answer &&
			this.steps.every((s) => s.state === 'waiting' || s.state === 'skipped')
		);
	}
	/** Those that still want you. */
	get left(): Step[] {
		return this.steps.filter((s) => !['done', 'skipped'].includes(s.state));
	}
	get failed(): Step | undefined {
		return this.steps.find((s) => s.state === 'failed');
	}
	/** The one at the prompt or running. */
	get current(): Step | undefined {
		return this.steps.find((s) => s.state === 'placed' || s.state === 'running');
	}
	/** The next one to place: after the last that ran, else the first that waits. */
	get next(): Step | undefined {
		const at = this.steps.findLastIndex((s) => !['waiting', 'skipped'].includes(s.state));
		return (
			this.steps.slice(at + 1).find((s) => s.state === 'waiting') ??
			this.steps.find((s) => s.state === 'waiting')
		);
	}

	/** A block whose commands set things for each other: they need one shell. */
	together(block: number): boolean {
		return this.steps.some((s) => s.block === block && setsUp(s.text));
	}

	set(step: Step, changes: Partial<Step>) {
		const at = this.steps.findIndex((s) => s.key === step.key);
		if (at >= 0) this.steps[at] = { ...this.steps[at], ...changes };
		this.#keep();
	}

	/** It is at the prompt now, and no other is. */
	placed(step: Step, sent: string) {
		for (const s of this.steps) if (s.state === 'placed') this.set(s, { state: 'waiting' });
		this.sent = sent;
		this.owed = null;
		this.set(step, { state: 'placed', code: null, ms: null, output: '', ran: null });
	}

	/** The line at the prompt was thrown away: the placed one waits again. */
	dropped() {
		const placed = this.steps.find((s) => s.state === 'placed');
		if (placed) this.set(placed, { state: 'waiting' });
	}

	/** The shell began a command: the placed one, or one of the list typed by hand. */
	began(command: string | null) {
		const placed = this.steps.find((s) => s.state === 'placed');
		if (placed) {
			const sent = this.sent ?? placed.text;
			if (command === null || same(command, sent) || program(command) === program(sent)) {
				const changed = command !== null && !same(command, sent);
				return this.set(placed, { state: 'running', ran: changed ? command : null });
			}
			// NOTE: something else was run first: it no longer stands at the prompt
			this.set(placed, { state: 'waiting' });
		}
		const typed = command === null ? undefined : this.left.find((s) => same(s.text, command));
		if (typed) this.set(typed, { state: 'running', ran: null });
	}

	/** @returns The step that ended, as it is now. */
	ended(ran: Ran): Step | undefined {
		const step = this.steps.find((s) => s.state === 'running');
		if (!step) return undefined;
		this.set(step, {
			state: ran.code ? 'failed' : 'done',
			code: ran.code,
			ms: ran.ms,
			output: ran.output
		});
		return this.steps.find((s) => s.key === step.key);
	}

	#keep() {
		const all = kept();
		all[this.#session] = { of: this.of, steps: $state.snapshot(this.steps), at: Date.now() };
		const old = Object.entries(all).sort((a, b) => b[1].at - a[1].at);
		try {
			localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(old.slice(0, KEPT))));
		} catch {
			// NOTE: a full store: the list still works, it is not kept
		}
	}
}

// NOTE: a plain map: what is in it is reactive, which ones there are nobody asks
// eslint-disable-next-line svelte/prefer-svelte-reactivity
const lists = new Map<string, Handed>();

/** A session's list. */
export function handed(session: string): Handed {
	let list = lists.get(session);
	if (!list) lists.set(session, (list = new Handed(session)));
	return list;
}
