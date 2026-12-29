// The workspaces with how they stand on the machines, archived ones too:
// what the Workspaces page manages, for a token that may.

import { offBecause } from './access';
import { access, needs } from './access.svelte';
import { background, Unauthorized } from './api/client';
import { fetchWorkspaces, sayOnMachine } from './api/index';
import type { MachineChoice, WorkspaceCard, WorkspaceMachine } from './api/types';
import { live } from './live/store.svelte';
import { isQuestion, type MachineSay } from './workspace-registry';

/** What is asked about a workspace in a dialog of its own. */
export type WorkspaceAsk = 'rename' | 'directory' | 'machine' | 'archive' | 'restore' | 'delete';

class WorkspacesStore {
	/** The dialog that is open, with the workspace it is about and, where it
	 * is about one machine, that machine and what it is to do; the shell
	 * shows it, so it outlives the page of a workspace that goes. */
	asked = $state<{ what: WorkspaceAsk | null; ws: string; host: string; act: MachineSay }>({
		what: null,
		ws: '',
		host: '',
		act: 'use'
	});
	cards = $state<WorkspaceCard[]>([]);
	/** The hub has answered once. */
	ready = $state(false);
	active = $derived(this.cards.filter((c) => c.archived_at === null));
	archived = $derived(this.cards.filter((c) => c.archived_at !== null));
	/** The directories nobody said yet whether they are the workspace. */
	questions = $derived(
		this.active.flatMap((card) =>
			card.machines.filter(isQuestion).map((machine) => ({ card, machine }))
		)
	);

	ask(what: WorkspaceAsk, ws: string, host = '', act: MachineSay = 'use') {
		this.asked = { what, ws, host, act };
	}

	get(id: string): WorkspaceCard | undefined {
		return this.cards.find((c) => c.id === id);
	}

	/** Whether this token manages workspaces: one held to some does not. */
	get may(): boolean {
		return access.can('workspaces:manage') && !access.limited;
	}

	/** Why this token does not change workspaces, if it may not. */
	get why(): string | undefined {
		return access.held('manage the workspaces') ?? access.why('workspaces:manage');
	}

	/** The same as attributes, to spread last on a control. */
	get off() {
		return {
			...needs('workspaces:manage'),
			...offBecause(access.held('manage the workspaces'))
		};
	}

	async load() {
		if (!this.may) return;
		try {
			this.cards = await (this.ready ? background(fetchWorkspaces) : fetchWorkspaces());
			this.ready = true;
		} catch (e) {
			// NOTE: the page shows the workspaces without their directories then
			if (e instanceof Unauthorized) live.needToken = true;
		}
	}

	/** Takes how the workspace `id` stands on the machines now. */
	stands(id: string, machines: WorkspaceMachine[]) {
		this.cards = this.cards.map((c) => (c.id === id ? { ...c, machines } : c));
	}

	/** Says what `host` does about the workspace `id`.
	 *
	 * @returns why the hub refused; '' when it is done
	 */
	async say(id: string, host: string, body: MachineChoice): Promise<string> {
		try {
			this.stands(id, await sayOnMachine(id, host, body));
			return '';
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			return (e as Error).message;
		}
	}
}

export const workspaces = new WorkspacesStore();
