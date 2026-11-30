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
import FileDiffIcon from '@lucide/svelte/icons/file-diff';
import type { Session } from './api/types';
import ChangesTab from './components/session/pane/ChangesTab.svelte';

/** What a tab's component is given. */
export type PaneProps = {
	session: Session;
	/** What the tab shows, as `pane.show` was told (a worktree's path for
	 * Changes); null leaves the choice to the tab. */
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
	{ id: 'changes', label: 'Changes', icon: FileDiffIcon, component: ChangesTab }
];

type Stored = { open: boolean; tab: string; target: string | null; at: number };

const PANE_KEY = 'ccdash.pane';
/** Sessions whose pane is remembered; the longest untouched go first. */
const KEPT = 40;
const CLOSED: Stored = { open: false, tab: PANE_TABS[0].id, target: null, at: 0 };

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
	#all = $state<Record<string, Stored>>(load());

	/** The pane of a session as it was left; closed for one never opened. */
	of(session: string): Stored {
		const stored = this.#all[session];
		if (!stored) return CLOSED;
		return PANE_TABS.some((t) => t.id === stored.tab) ? stored : { ...stored, tab: CLOSED.tab };
	}

	/**
	 * Opens a session's pane on a tab.
	 *
	 * @param session - The session's id.
	 * @param tab - The tab's id (`PANE_TABS`); the one last shown when left out.
	 * @param target - What the tab shows; kept as it was when left out.
	 */
	show(session: string, tab?: string, target?: string | null) {
		const now = this.of(session);
		this.#put(session, {
			open: true,
			tab: tab ?? now.tab,
			target: target === undefined ? now.target : target
		});
	}

	close(session: string) {
		this.#put(session, { open: false });
	}

	toggle(session: string) {
		this.#put(session, { open: !this.of(session).open });
	}

	#put(session: string, changes: Partial<Stored>) {
		const all = { ...this.#all, [session]: { ...this.of(session), ...changes, at: Date.now() } };
		const kept = Object.entries(all)
			.sort(([, a], [, b]) => b.at - a.at)
			.slice(0, KEPT);
		this.#all = Object.fromEntries(kept);
		localStorage.setItem(PANE_KEY, JSON.stringify(this.#all));
	}
}

export const pane = new Pane();
