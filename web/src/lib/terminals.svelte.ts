// The shells tmux keeps on the machines, kept once for the whole panel and
// loaded again when a machine reports that its shells changed.

import { access } from './access.svelte';
import { Unauthorized } from './api/client';
import { fetchTerminals } from './api/index';
import type { HostShells, Shell } from './api/types';
import { live } from './live/store.svelte';

/** A shell with the machine it is on. */
export type HostShell = Shell & { host: string };

class Terminals {
	hosts = $state<HostShells[] | null>(null);
	failed = $state(false);
	/** Every machine's shells in one list; empty until loaded. */
	shells: HostShell[] = $derived(
		(this.hosts ?? []).flatMap((h) => h.shells.map((s) => ({ ...s, host: h.host })))
	);
	/** `live.terminals.n` the list was last asked for. */
	#asked = -1;

	/** Loads the list unless it was asked for at this change count already. */
	async refresh(n: number) {
		if (n === this.#asked) return;
		this.#asked = n;
		await this.load();
	}

	async load() {
		try {
			this.hosts = (await fetchTerminals()).hosts;
			this.failed = false;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			this.failed = true;
			this.#asked = -1;
		}
	}
}

export const terminals = new Terminals();

/**
 * Keeps the shared list fresh while the calling component lives. Call it
 * while the component is set up.
 *
 * @returns The shared store.
 */
export function useTerminals(): Terminals {
	$effect(() => {
		const n = live.terminals.n;
		// NOTE: read on a session's page too: nothing for a token without shells
		if (live.ready && access.can('shells:read')) terminals.refresh(n);
	});
	return terminals;
}

/** What to call a shell: its name, else what runs in it and where. */
export const shellName = (s: Shell) =>
	s.title || `${s.command || 'shell'} · ${s.cwd.replace(/\/+$/, '').split('/').pop() || '/'}`;
