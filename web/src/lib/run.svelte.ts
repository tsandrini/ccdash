// "Run" on the commands Claude suggests: the commands of a shell code
// block are queued for the session and handed to a shell one at a time,
// placed at its prompt unsent, so each can be read, changed and sent with
// Enter, or skipped. Nothing here runs anything by itself.

import { getContext, setContext } from 'svelte';
import { goto } from '$app/navigation';

const KEY = 'ccdash.run';

/** The commands waiting for a shell. */
export class Queue {
	commands = $state<string[]>([]);
	/** The index of the next one to place. */
	next = $state(0);
	/** Run was pressed and nothing has seen to a shell for it yet. */
	pressed = $state(false);
	/** The first command is still to be placed, once the shell is ready. */
	owed = $state(false);

	get left(): string[] {
		return this.commands.slice(this.next);
	}

	/** Queues a block's commands in place of what was waiting. */
	load(commands: string[]) {
		this.commands = commands;
		this.next = 0;
		this.pressed = true;
		this.owed = true;
	}

	/** The next command, taken off the queue; none when it is empty. */
	take(): string | null {
		const command = this.commands[this.next] ?? null;
		if (command !== null) this.next += 1;
		return command;
	}

	clear() {
		this.commands = [];
		this.next = 0;
		this.pressed = false;
		this.owed = false;
	}
}

/** Commands on their way to a new shell that no session's page opens:
 * the Terminals page takes them up. */
export type Handoff = {
	host: string;
	/** Where the shell starts. */
	cwd: string;
	commands: string[];
	/** The shell's name. */
	title: string;
};

class Handoffs {
	waiting = $state<Handoff | null>(null);

	/** The hand-off, taken: it is for one shell. */
	take(): Handoff | null {
		const handoff = this.waiting;
		this.waiting = null;
		return handoff;
	}
}

export const handoffs = new Handoffs();

/**
 * Opens a shell on a machine with commands to place at its prompt, one at
 * a time and unsent, from a page that is no session's: the Terminals page
 * shows it.
 *
 * @param handoff - The machine, the directory, the commands and a name.
 */
export function runOn(handoff: Handoff): void {
	handoffs.waiting = handoff;
	goto('/terminals');
}

/** What a session's page offers its code blocks. */
export type Runner = {
	queue: Queue;
	/** The session's machine keeps shells: without them there is no Run. */
	able: () => boolean;
	/** Queues `commands` and brings the session's shell into view. */
	run: (commands: string[]) => void;
	/** Where the shell is, for the button's words ("on navi"). */
	where: () => string;
};

/**
 * Makes the commands of the calling page's code blocks runnable.
 *
 * @param show - Brings a shell for the session into view.
 * @param able - Whether the session's machine keeps shells.
 * @returns The runner the page's code blocks will find.
 */
export function provideRunner(show: () => void, able: () => boolean): Runner {
	const queue = new Queue();
	const runner: Runner = {
		queue,
		able,
		run: (commands) => {
			queue.load(commands);
			show();
		},
		where: () => "on the session's machine"
	};
	setContext(KEY, runner);
	return runner;
}

/**
 * Makes the commands of the calling page's code blocks runnable where the
 * page has no shell of its own (a past session): Run opens one on the
 * Terminals page.
 *
 * @param target - The machine, the directory and a name for the shell;
 *   null while there is no machine that keeps shells to run on.
 * @returns The runner the page's code blocks will find.
 */
export function provideHandoff(target: () => Omit<Handoff, 'commands'> | null): Runner {
	const runner: Runner = {
		queue: new Queue(),
		able: () => target() !== null,
		run: (commands) => {
			const to = target();
			if (to) runOn({ ...to, commands });
		},
		where: () => `on ${target()?.host ?? 'its machine'}, on the Terminals page`
	};
	setContext(KEY, runner);
	return runner;
}

/** The runner of the page a component is on; none outside a session's page. */
export const useRunner = (): Runner | undefined => getContext<Runner | undefined>(KEY);

/** The context a code block mounted by hand is given, so it finds the runner. */
export const runnerContext = (runner: Runner | undefined): Map<string, unknown> =>
	// NOTE: `mount` wants a plain Map; nothing reads it reactively
	// eslint-disable-next-line svelte/prefer-svelte-reactivity
	new Map(runner ? [[KEY, runner]] : []);
