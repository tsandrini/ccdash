// Looking into a subagent of a session: its run read from the hub, and
// again as it works; and the ways to it. It is shown beside its session's
// chat, in the dock's Agents module, or has the whole page. The address
// `/sessions/<id>?agent=<agent>` opens it beside, with `&whole` large.

import { untrack } from 'svelte';
import { goto } from '$app/navigation';
import { page } from '$app/state';
import { stamp, unsettled } from './agent-run';
import { ApiError, background, Unauthorized } from './api/client.js';
import { fetchAgentRun, type AgentRun, type Session, type Subagent } from './api/index.js';
import { dock } from './dock.svelte.js';
import { layout } from './layout.svelte.js';
import { live } from './live/store.svelte.js';
import { pane } from './pane.svelte.js';
import { shell } from './shell.svelte.js';

/** Reads again at most this often while the subagent works, and on a slow
 * line no more than a tenth of the time. */
const EVERY_MS = 1200;
const SLOW = 10;
/** Until a read that failed is tried again. */
const RETRY_MS = 3000;
/** Reads for an end the hub told before its store had it. */
const END_READS = 3;
const NOT_FOUND = 404;

class Reader {
	run = $state.raw<AgentRun | null>(null);
	missing = $state(false);
	error = $state('');
	/** The stamp of the subagent when what is shown was asked for. */
	of = $state<string | null>(null);
	#want: string | null = null;
	#sub: Subagent | undefined;
	#busy = false;
	#next_at = -Infinity;
	#ends = 0;
	#timer: ReturnType<typeof setTimeout> | null = null;
	#stopped = false;

	constructor(
		readonly session: string,
		readonly agent: string
	) {}

	/** Reads the run, unless it was read just now: then in a moment. */
	ask(of: string, sub: Subagent | undefined) {
		this.#want = of;
		this.#sub = sub;
		this.#ends = 0;
		this.#next();
	}

	#next() {
		if (this.#busy || this.#timer || this.#stopped || this.#want === null) return;
		const wait = this.#next_at - performance.now();
		if (wait <= 0) return void this.#read(this.#want);
		this.#timer = setTimeout(() => {
			this.#timer = null;
			this.#next();
		}, wait);
	}

	async #read(of: string) {
		this.#want = null;
		this.#busy = true;
		const from = performance.now();
		let pause = EVERY_MS;
		try {
			const read = () => fetchAgentRun(this.session, this.agent);
			const run = await (this.run ? background(read) : read());
			if (this.#stopped) return;
			this.run = run;
			this.missing = false;
			this.error = '';
			pause = Math.max(pause, SLOW * (performance.now() - from));
			if (unsettled(run, this.#sub) && this.#ends++ < END_READS) this.#want ??= of;
			else this.of = of;
		} catch (e) {
			if (this.#stopped) return;
			if (e instanceof Unauthorized) live.needToken = true;
			this.missing = e instanceof ApiError && e.status === NOT_FOUND;
			this.error = this.missing ? '' : (e as Error).message;
			if (e instanceof ApiError && e.status < 500) this.of = of;
			else {
				this.#want ??= of;
				pause = RETRY_MS;
			}
		} finally {
			this.#busy = false;
			this.#next_at = from + pause;
			this.#next();
		}
	}

	stop() {
		this.#stopped = true;
		if (this.#timer) clearTimeout(this.#timer);
	}
}

/** A subagent somebody looks into. */
export type Look = {
	/** The subagent while its session lists it: until your next prompt. */
	readonly sub: Subagent | undefined;
	/** It works right now. */
	readonly works: boolean;
	/** What it was told, did and said; null until it is read. */
	readonly run: AgentRun | null;
	/** The hub has nothing of it. */
	readonly missing: boolean;
	/** Why it could not be read; empty when it was. */
	readonly error: string;
	/** `run` is what the hub has now: a change since is not on its way. */
	readonly fresh: boolean;
};

/**
 * Follows a subagent's run while the component that calls this is there.
 *
 * @param session - Its session.
 * @param agent - Its id; null for none.
 */
export function useRun(
	session: () => Session | null | undefined,
	agent: () => string | null
): Look {
	// NOTE: values of their own: every live change makes a new session, not a new reader
	const id = $derived(session()?.id);
	const who = $derived(agent());
	const reader = $derived(id && who ? new Reader(id, who) : null);
	const sub = $derived(session()?.subagents.find((a) => a.id === who));
	const now = $derived(stamp(sub));
	$effect(() => {
		const current = reader;
		return () => current?.stop();
	});
	$effect(() => {
		const [current, of] = [reader, now];
		untrack(() => current?.ask(of, sub));
	});
	return {
		get sub() {
			return sub;
		},
		get works() {
			return sub?.ended_at === null;
		},
		get run() {
			return reader?.run ?? null;
		},
		get missing() {
			return reader?.missing ?? false;
		},
		get error() {
			return reader?.error ?? '';
		},
		get fresh() {
			return reader?.of === now;
		}
	};
}

/** The address of a subagent beside its session's chat. */
export const agentHref = (session: string, agent: string): string =>
	`/sessions/${session}?agent=${encodeURIComponent(agent)}`;

/** This page with a subagent large, or with none: its tab stays. */
function large(agent: string | null): URL {
	const url = new URL(page.url.href);
	for (const key of ['agent', 'whole']) url.searchParams.delete(key);
	if (agent) {
		url.searchParams.set('agent', agent);
		url.searchParams.set('whole', '');
	}
	return url;
}

/** The subagent the page's address names, and whether it has the page. */
export const named = (): { agent: string | null; whole: boolean } => ({
	agent: page.url.searchParams.get('agent'),
	whole: page.url.searchParams.has('whole')
});

const docked = () => layout.now.dock !== 'classic';

/** The subagent of a session that is looked into, wherever it is shown. */
export function lookedInto(session: string): string | null {
	const { agent, whole } = named();
	if (agent && whole) return agent;
	if (docked())
		return dock.session === session && dock.shown.includes('agents')
			? pane.target(session, 'agents')
			: null;
	const side = pane.of(session);
	return side.open && side.tab === 'agents' ? side.target : null;
}

/**
 * Looks into a subagent from its session's page: where one is shown
 * already, large or beside the chat.
 *
 * @param session - The session's id.
 * @param agent - The subagent's; null for all of them, or back to the chat.
 */
export function look(session: string, agent: string | null) {
	if (!named().whole) return pane.show(session, 'agents', agent);
	const side = pane.of(session);
	if (agent) {
		// NOTE: back at the chat, the one looked into last is beside it
		if (docked()) pane.aim(session, 'agents', agent);
		else if (side.open && side.tab === 'agents') pane.show(session, 'agents', agent);
		return goto(large(agent), { replace: true, reset: false, state: page.state });
	}
	// NOTE: a sheet would lie over the chat
	if (shell.aside === 'over') {
		pane.close(session);
		dock.open = false;
	}
	if (page.state.enlarged) history.back();
	else goto(large(null), { replace: true, reset: false });
}

/** Gives a subagent of the session on this page the whole page. */
export const enlarge = (agent: string) =>
	goto(large(agent), { reset: false, state: { ...page.state, enlarged: true } });

/**
 * For a click on a link to a subagent (`agentHref`): on the page of its
 * session it is shown there, without another entry in the history.
 *
 * @param event - The click; one that opens a tab or a window is left alone.
 * @param session - The session's id.
 * @param agent - The subagent's.
 */
export function follow(event: MouseEvent, session: string, agent: string) {
	if (event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
	if (page.url.pathname !== `/sessions/${session}`) return;
	event.preventDefault();
	look(session, agent);
}
