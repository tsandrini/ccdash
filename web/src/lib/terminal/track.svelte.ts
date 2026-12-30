// What a shell is doing, from what it tells the terminal itself: every
// shell that takes pastes whole says when its prompt is up (`?2004h`) and
// when it gives the screen to a command (`?2004l`); fish also says which
// command (OSC 133;C), what came of it (133;D) and its directory (OSC 7).

import type { IMarker, Terminal } from '@xterm/xterm';

/** A command that ended. */
export type Ran = {
	/** What was run, as the shell tells it; null when it does not. */
	command: string | null;
	/** Its exit code; null when the shell does not tell. */
	code: number | null;
	ms: number;
	/** The end of what it printed. */
	output: string;
};

/** How long a prompt has to stand still. */
const CALM_MS = 140;
/** How much of an output's end is kept. */
const TAIL = 60;

export class ShellTrack {
	/** `unknown` until the shell says something: a kept one with a program in front. */
	at = $state<'unknown' | 'prompt' | 'running'>('unknown');
	/** What runs, and since when. */
	command = $state<string | null>(null);
	since = $state(0);
	cwd = $state<string | null>(null);
	/** The prompt stands still: fish draws it two or three times over, and loses what comes meanwhile. */
	calm = $state(false);
	/** Something was typed at this prompt already. */
	touched = $state(false);
	/** It tells what came of a command: fish does. */
	tells = $state(false);
	/** The prompt is one inside another program: a shell over ssh, a bash in fish. */
	inside = $state(false);

	onstart: (command: string | null) => void = () => {};
	onend: (ran: Ran) => void = () => {};
	/** The line at the prompt was thrown away (Ctrl C). */
	ondrop: () => void = () => {};

	#from: IMarker | undefined;
	#named = false;
	#busy = false;
	#dropped = false;
	#settling: ReturnType<typeof setTimeout> | undefined;

	/**
	 * Listens to what the shell on `term` says.
	 *
	 * @param term - The terminal; the listeners go with it.
	 */
	watch(term: Terminal) {
		const modes = (up: boolean) => (params: (number | number[])[]) => {
			if (params.includes(2004) && term.buffer.active.type === 'normal')
				if (up) this.#prompt(term);
				else this.#left(term);
			return false;
		};
		term.parser.registerCsiHandler({ prefix: '?', final: 'h' }, modes(true));
		term.parser.registerCsiHandler({ prefix: '?', final: 'l' }, modes(false));
		term.parser.registerOscHandler(133, (data) => {
			const [what, ...rest] = data.split(';');
			if (what === 'C') {
				const line = rest.find((r) => r.startsWith('cmdline_url='))?.slice(12);
				if (!this.#busy) this.#begin(term);
				this.#named = this.tells = true;
				this.#from?.dispose();
				this.#from = term.registerMarker(0);
				this.command = line === undefined ? null : unescaped(line);
				this.onstart(this.command);
			} else if (what === 'A') {
				// NOTE: only a shell that names its commands says it takes clicks (fish)
				if (rest.some((r) => r.startsWith('click_events'))) this.tells = true;
			} else if (what === 'D') {
				const code = Number.parseInt(rest[0] ?? '', 10);
				this.#end(term, Number.isNaN(code) ? null : code);
				this.inside = false;
			}
			return true;
		});
		term.parser.registerOscHandler(7, (data) => {
			const path = /^file:\/\/[^/]*(\/.*)$/.exec(data)?.[1];
			if (path) this.cwd = unescaped(path);
			return true;
		});
	}

	/** The prompt is about to be drawn again: its size changed. */
	stir() {
		clearTimeout(this.#settling);
		this.calm = false;
		this.#settling = setTimeout(() => (this.calm = this.at === 'prompt'), CALM_MS);
	}

	/** Nothing is known: the screen is drawn anew. */
	forget() {
		clearTimeout(this.#settling);
		this.calm = false;
		this.at = 'unknown';
		this.command = null;
		this.#busy = this.#named = this.#dropped = false;
	}

	/**
	 * Takes note of what you type at the prompt.
	 *
	 * @param data - The keys, as the terminal sends them.
	 */
	typed(data: string) {
		this.touched = true;
		if (this.at !== 'prompt' || data !== '\x03') return;
		this.#dropped = true;
		this.ondrop();
	}

	#left(term: Terminal) {
		// NOTE: fish draws its prompt anew the same way; what it runs it names
		if (this.at !== 'prompt' || (this.tells && !this.inside)) return;
		if (this.#dropped) return void (this.#dropped = false);
		this.#begin(term);
		this.onstart(null);
	}

	#begin(term: Terminal) {
		clearTimeout(this.#settling);
		this.calm = false;
		this.at = 'running';
		this.command = null;
		this.since = Date.now();
		this.#busy = true;
		this.#named = this.#dropped = false;
		this.#from?.dispose();
		this.#from = term.registerMarker(0);
	}

	#prompt(term: Terminal) {
		if (this.#busy) {
			// NOTE: named and not ended, yet there is a prompt: the command has one of its own
			if (this.#named) this.inside = true;
			this.#end(term, null);
		}
		this.#dropped = false;
		// NOTE: fish draws it again under what is typed already
		if (this.at !== 'prompt') this.touched = false;
		this.at = 'prompt';
		this.stir();
	}

	#end(term: Terminal, code: number | null) {
		if (!this.#busy) return;
		this.#busy = false;
		const ran: Ran = {
			command: this.command,
			code,
			ms: Date.now() - this.since,
			output: this.#printed(term)
		};
		this.command = null;
		this.onend(ran);
	}

	#printed(term: Terminal): string {
		const buffer = term.buffer.active;
		const end = buffer.baseY + buffer.cursorY;
		const start = Math.max(this.#from?.line ?? end, end - 400);
		const out: string[] = [];
		for (let y = start; y <= end; y++) {
			const line = buffer.getLine(y);
			if (!line) continue;
			const text = line.translateToString(true);
			// NOTE: a line the terminal wrapped is one line
			if (line.isWrapped && out.length) out[out.length - 1] += text;
			else out.push(text);
		}
		return out.slice(-TAIL).join('\n').trim();
	}
}

function unescaped(text: string): string {
	try {
		return decodeURIComponent(text);
	} catch {
		return text;
	}
}
