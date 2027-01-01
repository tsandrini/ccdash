// What can be done with a shell a machine keeps, for its tab in a
// session's pane and its row on Terminals: another name, how long it may
// sit idle (`terminal/ShellTimeout.svelte`), and ending it, which asks
// first (`terminal/EndShell.svelte`); both mounted once in the shell.

import PencilIcon from '@lucide/svelte/icons/pencil';
import TimerIcon from '@lucide/svelte/icons/timer';
import SquareTerminalIcon from '@lucide/svelte/icons/square-terminal';
import CircleOffIcon from '@lucide/svelte/icons/circle-off';
import { access } from './access.svelte';
import { killTerminal, renameTerminal } from './api/index';
import type { Shell } from './api/types';
import { live } from './live/store.svelte';
import type { Menu, MenuItem } from './menu';
import { copyPath } from './menu-links';
import { renamer } from './renamer.svelte';
import { shared } from './settings.svelte';
import { IDLE_HOURS, timeoutOf, timeoutWords } from './shell-idle';

export type ShellRef = {
	/** Null while it is still starting. */
	id: string | null;
	host: string;
	/** What it is called, or what stands for a name. */
	name: string;
	/** The directory it is in, where that is known. */
	cwd?: string;
	/** What runs in it, where that is known. */
	command?: string;
	/** As its machine lists it; none before it does. */
	kept?: Shell;
	/** What to do here once it has ended. */
	ended?: () => void;
};

/** A form about one shell. */
class About {
	open = $state(false);
	shell = $state.raw<ShellRef | null>(null);

	ask(shell: ShellRef) {
		this.shell = shell;
		this.open = true;
	}
}

/** The question before a shell is ended. */
export const ender = new About();
/** How long a shell may sit idle. */
export const timer = new About();

/** Ends a shell with everything that runs in it. */
export async function endShell(shell: ShellRef) {
	if (shell.id) await killTerminal(shell.id, shell.host);
	shell.ended?.();
}

const why = (shell: ShellRef) =>
	access.why('shells:use') ??
	(live.connected(shell.host) ? undefined : `${shell.host} is offline.`);

export function renameShell(shell: ShellRef) {
	const { id, host } = shell;
	if (!id || why(shell)) return;
	renamer.show({
		title: 'Name the shell',
		hint: 'For the tabs and the list of terminals; nothing changes in the shell.',
		now: shell.name,
		max: 80,
		needs: 'shells:use',
		save: (name) => renameTerminal(id, host, name)
	});
}

/** Why a shell cannot be given an idle timeout now; none when it can. */
export function whyNoTimeout(shell: ShellRef): string | undefined {
	const off = why(shell);
	if (off !== undefined) return off;
	if (!shell.kept) return 'It is still starting.';
	// NOTE: a collector before protocol 44, which would not know the question either
	if (shell.kept.doing.is === 'unknown')
		return `${shell.host} does not say whether a shell is idle: it may need a newer ccdash.`;
}

/** When a shell ends by itself, in a line. */
function whenItEnds(shell: ShellRef): string | undefined {
	if (!shell.kept || shell.kept.doing.is === 'unknown') return;
	const mins = timeoutOf(shell.kept, shared.get<number>(IDLE_HOURS));
	return mins ? `Ends after ${timeoutWords(mins)} idle` : 'Never ends by itself';
}

/**
 * The menu of a shell.
 *
 * @param shell - The shell.
 * @param open - Shows its terminal; none where it is the tab itself.
 */
export function shellMenu(shell: ShellRef, open?: () => void): Menu {
	const off = why(shell);
	const first: MenuItem[] = open
		? [{ id: 'open', label: 'Open', icon: SquareTerminalIcon, why: off, run: open }]
		: [];
	return {
		label: shell.name,
		groups: [
			[
				...first,
				{
					id: 'rename',
					label: 'Rename…',
					icon: PencilIcon,
					why: off ?? (shell.id ? null : 'It is still starting.'),
					run: () => renameShell(shell)
				},
				{
					id: 'timeout',
					label: 'Idle timeout…',
					icon: TimerIcon,
					about: whenItEnds(shell),
					why: whyNoTimeout(shell),
					run: () => timer.ask(shell)
				}
			],
			shell.cwd ? [copyPath(shell.cwd)] : [],
			[
				{
					id: 'end',
					label: 'End…',
					icon: CircleOffIcon,
					destructive: true,
					why: off,
					run: () => ender.ask(shell)
				}
			]
		]
	};
}
