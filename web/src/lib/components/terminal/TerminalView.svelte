<script lang="ts" module>
	/** Where a view stands with its shell. */
	export type TerminalState = 'connecting' | 'ready' | 'lost' | 'ended';
</script>

<script lang="ts">
	// One shell on a machine, as a terminal: xterm.js on a socket through
	// the hub. Given a shell's id it attaches (the screen as it stands is
	// replayed first); given none it starts one in `cwd` and reports the id.
	// It follows its box's size, the panel's colours, and a lost socket
	// (it attaches again by itself, the shell having run on meanwhile). A
	// shell that ended, or that another device took over, says so.
	import { onDestroy, onMount, untrack } from 'svelte';
	import '@xterm/xterm/css/xterm.css';
	import type { Terminal } from '@xterm/xterm';
	import type { FitAddon } from '@xterm/addon-fit';
	import type { Ended } from '#lib/api/types.js';
	import { access } from '#lib/access.svelte.js';
	import { ApiError, Unauthorized } from '#lib/api/client.js';
	import { attachTerminal, openTerminal } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { binary, CLOSE, control, parse, socketUrl, typed } from '#lib/terminal/frames.js';
	import { shellKey } from '#lib/terminal/keys.js';
	import { terminalFont, terminalTheme } from '#lib/terminal/theme.js';
	import { ShellTrack } from '#lib/terminal/track.svelte.js';
	import { cn } from '#lib/utils.js';
	import KeyBar from './KeyBar.svelte';

	let {
		host,
		id = null,
		cwd = '',
		title = undefined,
		session = undefined,
		active = true,
		onid,
		onstate,
		class: className = ''
	}: {
		host: string;
		/** The shell to attach; null starts a new one. */
		id?: string | null;
		/** A new shell's directory (the machine's home when it has no such one). */
		cwd?: string;
		/** A new shell's name. */
		title?: string;
		/** The Claude Code session a new shell is opened for. */
		session?: string;
		/** It shows: an inactive view neither connects nor measures itself. */
		active?: boolean;
		/** A new shell has its id. */
		onid?: (id: string) => void;
		onstate?: (state: TerminalState) => void;
		class?: string;
	} = $props();

	const PING_MS = 30_000;
	/** A lost socket is tried again after this long, doubling to the cap, for ten minutes. */
	const RETRY_MS = 2000;
	const RETRY_CAP_MS = 30_000;
	const RETRY_FOR_MS = 600_000;
	const SCROLLBACK = 5000;

	let box = $state<HTMLDivElement | null>(null);
	let phase = $state<TerminalState>('connecting');
	let note = $state('');
	let ended = $state<Ended | null>(null);
	/** The Ctrl of the key bar is down for the next key. */
	let ctrl = $state(false);

	/** What the shell does, as it tells it. */
	export const track = new ShellTrack();

	let term: Terminal | null = null;
	let fit: FitAddon | null = null;
	let socket: WebSocket | null = null;
	let shell = $state(untrack(() => id));
	let leaving = false;
	/** What goes in now is not typed by you. */
	let placing = false;
	let connecting = false;
	let started = false;
	let retry: ReturnType<typeof setTimeout> | undefined;
	let retryMs = RETRY_MS;
	let lostAt = 0;
	let ping: ReturnType<typeof setInterval> | undefined;
	let frame = 0;
	let observer: ResizeObserver | null = null;
	let restyle: MutationObserver | null = null;
	let ready: () => void = () => {};
	// NOTE: a view asked to connect before xterm's chunks arrived waits for them
	const mounted = new Promise<void>((resolve) => (ready = resolve));

	const coarse = typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches;

	/** The hub's and the machines' words as a sentence of the panel's. */
	const sentence = (text: string) =>
		text && text[0].toUpperCase() + text.slice(1) + (/[.!?…]$/.test(text) ? '' : '.');

	function set(next: TerminalState, text = '') {
		phase = next;
		note = sentence(text);
		onstate?.(next);
	}

	/** Fits the grid to the box; nothing for a box that does not show. */
	function refit() {
		if (!term || !fit || !box || box.clientWidth === 0 || box.clientHeight === 0) return;
		fit.fit();
	}

	function scheduleFit() {
		cancelAnimationFrame(frame);
		frame = requestAnimationFrame(refit);
	}

	function send(bytes: Uint8Array<ArrayBuffer>) {
		if (socket?.readyState === WebSocket.OPEN) socket.send(bytes);
	}

	/**
	 * Puts a command at the shell's prompt, unsent: what stood there is
	 * cleared, and the command arrives as a paste, so a shell that takes
	 * pastes whole keeps its line breaks as text.
	 *
	 * @param command - The command, of one line or several.
	 * @returns False when it was not placed: no shell is on the socket, or a
	 *   program has the whole screen (an editor, a pager) or still runs,
	 *   which would take the text as its own keys.
	 */
	export function place(command: string): boolean {
		if (!term || phase !== 'ready' || term.buffer.active.type === 'alternate') return false;
		if (track.at === 'running') return false;
		// NOTE: to the line's end, then the line emptied: what was left there would run with it
		send(typed('\x05\x15'));
		placing = true;
		term.paste(command);
		placing = false;
		term.focus();
		return true;
	}

	/**
	 * Whether a command stands at the prompt, as the screen shows it.
	 *
	 * @param command - The command that was placed.
	 */
	export function holds(command: string): boolean {
		if (!term) return false;
		const buffer = term.buffer.active;
		const end = buffer.baseY + buffer.cursorY;
		let text = '';
		for (let y = Math.max(0, end - term.rows); y <= buffer.baseY + term.rows; y++)
			text += buffer.getLine(y)?.translateToString(true) ?? '';
		// NOTE: its start is enough: a long one is folded or scrolled by the shell
		return text.replace(/\s+/g, '').includes(command.replace(/\s+/g, '').slice(0, 60));
	}

	export function focus() {
		term?.focus();
	}

	async function connect() {
		if (connecting || leaving) return;
		connecting = true;
		clearTimeout(retry);
		await mounted;
		if (leaving || !term) return;
		if (phase !== 'lost') set('connecting');
		refit();
		const [cols, rows] = [term.cols, term.rows];
		let ticket: string;
		// NOTE: said where the shell would be, and nothing asked of the hub
		const denied = access.why('shells:use');
		if (denied !== undefined) {
			connecting = false;
			return set('ended', denied);
		}
		try {
			if (shell) ticket = (await attachTerminal(shell, host, cols, rows)).ticket;
			else {
				const opened = await openTerminal({ host, cwd, cols, rows, title, session });
				shell = opened.id;
				ticket = opened.ticket;
				onid?.(opened.id);
			}
		} catch (e) {
			connecting = false;
			if (e instanceof Unauthorized) live.needToken = true;
			// NOTE: refused at the first try (the machine is off, keeps no shells): said, not tried on;
			// a shell that was on the screen is waited for, its machine may only be restarting
			if (e instanceof ApiError && e.status < 500 && !lostAt) return set('ended', e.message);
			return lose(e instanceof Error ? e.message : String(e));
		}
		ended = null;
		const ws = new WebSocket(socketUrl(ticket));
		ws.binaryType = 'arraybuffer';
		socket = ws;
		ws.onmessage = (event) => {
			if (typeof event.data !== 'string') return term?.write(new Uint8Array(event.data));
			const message = parse(event.data);
			if (message?.t === 'ready') {
				// NOTE: a kept shell's screen is drawn again on an empty one
				if (!message.fresh) term?.reset();
				track.forget();
				retryMs = RETRY_MS;
				lostAt = 0;
				set('ready');
				if (active) term?.focus();
			} else if (message?.t === 'closed') {
				ended = message.reason;
				note = message.error ?? '';
			}
		};
		ws.onopen = () => {
			connecting = false;
			clearInterval(ping);
			ping = setInterval(() => {
				if (ws.readyState === WebSocket.OPEN) ws.send(control({ t: 'ping' }));
			}, PING_MS);
		};
		ws.onclose = (event) => {
			connecting = false;
			clearInterval(ping);
			if (socket === ws) socket = null;
			if (leaving) return;
			if (ended === 'exit') set('ended', 'The shell exited.');
			else if (ended === 'killed') set('ended', 'The shell was ended.');
			else if (ended === 'idle')
				set('ended', 'The shell was ended: it had been idle for as long as it may be.');
			else if (ended === 'replaced') set('ended', 'Opened on another device.');
			// NOTE: "could not be brought up" may pass (the machine is restarting); "has ended" does not
			else if (ended === 'error' && event.code !== CLOSE.failed)
				set('ended', note || 'The shell has ended.');
			else {
				ended = null;
				lose(note || 'The connection was lost.');
			}
		};
	}

	/** A socket that went without a word: tried again, ever more slowly. */
	function lose(why: string) {
		if (leaving) return;
		lostAt ||= Date.now();
		if (!shell || Date.now() - lostAt > RETRY_FOR_MS) return set('ended', why);
		set('lost', why);
		retry = setTimeout(connect, retryMs);
		retryMs = Math.min(retryMs * 2, RETRY_CAP_MS);
	}

	/** Attaches again: after "opened on another device", or by hand. */
	function again() {
		lostAt = 0;
		retryMs = RETRY_MS;
		connect();
	}

	/** A key of the key bar; with its Ctrl down a letter becomes its control code. */
	function key(bytes: string) {
		if (ctrl && bytes.length === 1) {
			send(new Uint8Array([bytes.toUpperCase().charCodeAt(0) & 0x1f]));
			ctrl = false;
		} else send(typed(bytes));
		term?.focus();
	}

	async function paste() {
		try {
			term?.paste(await navigator.clipboard.readText());
		} catch {
			// NOTE: refused (no permission, plain http): the browser's own paste still works
		}
		term?.focus();
	}

	onMount(async () => {
		const [xterm, fitAddon, links, clipboard] = await Promise.all([
			import('@xterm/xterm'),
			import('@xterm/addon-fit'),
			import('@xterm/addon-web-links'),
			import('@xterm/addon-clipboard')
		]);
		if (leaving || !box) return;
		term = new xterm.Terminal({
			cursorBlink: true,
			fontFamily: terminalFont(),
			// NOTE: a phone's width holds few columns: smaller there
			fontSize: coarse ? 12 : 13,
			scrollback: SCROLLBACK,
			theme: terminalTheme()
		});
		fit = new fitAddon.FitAddon();
		term.loadAddon(fit);
		term.loadAddon(new links.WebLinksAddon());
		// NOTE: a program may set the clipboard (OSC 52), never read it
		term.loadAddon(
			new clipboard.ClipboardAddon(undefined, {
				readText: () => '',
				writeText: (_selection, text) => navigator.clipboard?.writeText(text)
			})
		);
		term.attachCustomKeyEventHandler((event) => {
			// NOTE: Ctrl+Shift+C copies; the browser would open its inspector
			if (event.type === 'keydown' && event.ctrlKey && event.shiftKey && event.code === 'KeyC') {
				const selection = term?.getSelection();
				if (selection) navigator.clipboard?.writeText(selection);
				event.preventDefault();
				return false;
			}
			const own = event.type === 'keydown' ? shellKey(event) : null;
			if (own !== null) {
				// NOTE: as typed input, so xterm scrolls down and drops the selection
				term?.input(own);
				event.preventDefault();
				return false;
			}
			if (ctrl && event.type === 'keydown' && event.key.length === 1) {
				key(event.key);
				event.preventDefault();
				return false;
			}
			return true;
		});
		track.watch(term);
		term.onData((data) => {
			// NOTE: not what the terminal answers by itself (where the cursor is, what it can do)
			// eslint-disable-next-line no-control-regex
			if (!placing && !/^\x1b(?:\[[?>\d;]*[cRnIO]|[\]P])/.test(data)) track.typed(data);
			send(typed(data));
		});
		term.onBinary((data) => send(binary(data)));
		term.onResize(({ cols, rows }) => {
			if (track.at === 'prompt') track.stir();
			if (socket?.readyState === WebSocket.OPEN) socket.send(control({ t: 'resize', cols, rows }));
		});
		term.open(box);
		observer = new ResizeObserver(scheduleFit);
		observer.observe(box);
		// NOTE: light or dark, the scheme and the wallpaper's colours all land on the root element
		restyle = new MutationObserver(() => {
			if (term) term.options.theme = terminalTheme();
		});
		restyle.observe(document.documentElement, {
			attributes: true,
			attributeFilter: ['class', 'style', 'data-scheme']
		});
		ready();
	});

	// It connects when it first shows, and measures itself again whenever it does.
	$effect(() => {
		if (!active) return;
		if (!started) {
			started = true;
			untrack(connect);
		}
		mounted.then(() => {
			scheduleFit();
			term?.focus();
		});
	});

	onDestroy(() => {
		leaving = true;
		clearTimeout(retry);
		clearInterval(ping);
		cancelAnimationFrame(frame);
		observer?.disconnect();
		restyle?.disconnect();
		socket?.close(1000);
		term?.dispose();
	});
</script>

<div class={cn('flex min-h-0 flex-col', className)} data-testid="terminal" data-state={phase}>
	<div class="relative min-h-0 flex-1 overflow-hidden rounded-md border bg-card p-1">
		<div bind:this={box} class="size-full" role="application" aria-label="Terminal"></div>
		{#if phase !== 'ready'}
			<div
				class="absolute inset-x-0 bottom-0 flex flex-wrap items-center gap-2 border-t bg-background/95 px-2 py-1.5 text-xs"
				role="status"
				data-testid="terminal-note"
			>
				{#if phase === 'connecting'}
					<span class="text-muted-foreground">Bringing the shell up on {host}…</span>
				{:else if phase === 'lost'}
					<span class="text-muted-foreground">{note} Trying again; the shell runs on.</span>
				{:else}
					<span>{note}</span>
					{#if ended === 'replaced' || ended === null}
						<Button size="xs" variant="outline" onclick={again}>
							{ended === 'replaced' ? 'Take it back' : 'Try again'}
						</Button>
					{/if}
				{/if}
			</div>
		{/if}
	</div>
	{#if coarse}
		<KeyBar {ctrl} onkey={key} onctrl={() => (ctrl = !ctrl)} onpaste={paste} />
	{/if}
</div>
