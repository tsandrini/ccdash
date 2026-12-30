// The side pane of a session's page: a second column next to the chat (a
// sheet over it on a narrow screen) with one tab per kind of thing a
// session works on. Closed until asked for; whether it is open, its tab
// and what the tab shows are kept per session on this device.
//
// The kinds are a registry: a new one (commands, a report, a terminal) is
// an entry in `PANE_TABS` and a component, and the chat opens it through
// `pane.show` without knowing it.

import type { Component } from 'svelte';
import { browser } from '$app/env';
import BotIcon from '@lucide/svelte/icons/bot';
import FileDiffIcon from '@lucide/svelte/icons/file-diff';
import SquareTerminalIcon from '@lucide/svelte/icons/square-terminal';
import type { Session } from './api/types';
import AgentsTab from './components/session/pane/AgentsTab.svelte';
import ChangesTab from './components/session/pane/ChangesTab.svelte';
import TerminalTab from './components/session/pane/TerminalTab.svelte';

/** What a tab's component is given. */
export type PaneProps = {
	session: Session;
	/** What the tab shows, as `pane.show` was told (a worktree's path for
	 * Changes, a shell's id for Terminal); null leaves the choice to the
	 * tab. Each tab has its own. */
	target: string | null;
	/** The tab shows something else now: kept as the pane's target. */
	ontarget: (target: string | null) => void;
};

export type PaneTab = {
	id: string;
	label: string;
	icon: Component;
	component: Component<PaneProps>;
};

/** The kinds of tab, in the order they are offered. */
export const PANE_TABS: PaneTab[] = [
	{ id: 'changes', label: 'Changes', icon: FileDiffIcon, component: ChangesTab },
	{ id: 'agents', label: 'Agents', icon: BotIcon, component: AgentsTab },
	{ id: 'terminal', label: 'Terminal', icon: SquareTerminalIcon, component: TerminalTab }
];

type Stored = {
	open: boolean;
	tab: string;
	/** What each tab shows, by tab id. */
	targets: Record<string, string | null>;
	at: number;
};
/** A session's pane as its page reads it: `target` is the shown tab's. */
export type PaneView = { open: boolean; tab: string; target: string | null };

const PANE_KEY = 'ccdash.pane';
/** Sessions whose pane is remembered; the longest untouched go first. */
const KEPT = 40;
const CLOSED: Stored = { open: false, tab: PANE_TABS[0].id, targets: {}, at: 0 };

function load(): Record<string, Stored> {
	if (!browser) return {};
	try {
		const raw = JSON.parse(localStorage.getItem(PANE_KEY) ?? '{}');
		return raw && typeof raw === 'object' ? raw : {};
	} catch {
		return {};
	}
}

class Pane {
	/** The dock takes over what the pane is asked to show. */
	instead: ((tab: string) => void) | null = null;
	#all = $state<Record<string, Stored>>(load());

	#stored(session: string): Stored {
		const stored = this.#all[session];
		if (!stored) return CLOSED;
		return {
			...stored,
			tab: PANE_TABS.some((t) => t.id === stored.tab) ? stored.tab : CLOSED.tab,
			// NOTE: entries written before tabs had targets of their own have none
			targets: stored.targets ?? {}
		};
	}

	/** The pane of a session as it was left; closed for one never opened. */
	of(session: string): PaneView {
		const { open, tab, targets } = this.#stored(session);
		return { open, tab, target: targets[tab] ?? null };
	}

	/** What a tab of a session shows, in view or not. */
	target(session: string, tab: string): string | null {
		return this.#stored(session).targets[tab] ?? null;
	}

	/** Changes what a tab shows, and no more: it need not be in view. */
	aim(session: string, tab: string, target: string | null) {
		this.#put(session, { targets: { ...this.#stored(session).targets, [tab]: target } });
	}

	/**
	 * Opens a session's pane on a tab.
	 *
	 * @param session - The session's id.
	 * @param tab - The tab's id (`PANE_TABS`); the one last shown when left out.
	 * @param target - What the tab shows; kept as it was when left out.
	 */
	show(session: string, tab?: string, target?: string | null) {
		const now = this.#stored(session);
		const shown = tab ?? now.tab;
		this.#put(session, {
			open: this.instead ? now.open : true,
			tab: shown,
			targets: target === undefined ? now.targets : { ...now.targets, [shown]: target }
		});
		this.instead?.(shown);
	}

	close(session: string) {
		this.#put(session, { open: false });
	}

	toggle(session: string) {
		this.#put(session, { open: !this.#stored(session).open });
	}

	#put(session: string, changes: Partial<Stored>) {
		const all = {
			...this.#all,
			[session]: { ...this.#stored(session), ...changes, at: Date.now() }
		};
		const kept = Object.entries(all)
			.sort(([, a], [, b]) => b.at - a.at)
			.slice(0, KEPT);
		this.#all = Object.fromEntries(kept);
		localStorage.setItem(PANE_KEY, JSON.stringify(this.#all));
	}
}

export const pane = new Pane();
