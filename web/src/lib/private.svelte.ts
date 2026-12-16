// What this device sees of private projects: its own setting (Settings ›
// Devices), a reveal for a few minutes (Shift P, the palette, the bar's
// chip), and, while it shows them, which projects are private. The hub
// leaves them out of everything it sends otherwise; a change reloads the
// page, so every view is read again with what the device sees now.

import { access } from './access.svelte';
import { del, getJson, postJson, putJson, Unauthorized } from './api/client';
import type { PrivateView } from './api/types';
import { live } from './live/store.svelte';

/** How long Shift P and the chip's button show private projects. */
export const REVEAL_MINUTES = 10;

class Privacy {
	view = $state<PrivateView | null>(null);
	error = $state('');
	busy = $state(false);
	/** Ticks every few seconds while a reveal runs, for its countdown. */
	now = $state(Date.now());
	#timer: ReturnType<typeof setInterval> | null = null;

	/** Some project is private. */
	get any() {
		return (this.view?.count ?? 0) > 0;
	}

	/** Shown for now only, until `reveal_until`. */
	get revealing() {
		const until = this.view?.reveal_until;
		return !this.view?.show && until != null && until > this.now;
	}

	/** This device shows private projects now. */
	get shown() {
		return Boolean(this.view?.show) || this.revealing;
	}

	/** Whole minutes the reveal has left, at least one while it runs. */
	get minutesLeft() {
		const until = this.view?.reveal_until ?? 0;
		return Math.max(1, Math.ceil((until - this.now) / 60_000));
	}

	/** Whether `project` of `workspace` is private (known only while shown). */
	isPrivate(workspace: string, project: string | null | undefined) {
		return Boolean(
			project && this.view?.projects.some((p) => p.workspace === workspace && p.project === project)
		);
	}

	async load() {
		try {
			this.view = await getJson<PrivateView>('private');
			this.error = '';
			this.tick();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else this.error = (e as Error).message;
		}
	}

	/** Whether this device shows private projects from now on. */
	setShow(show: boolean) {
		return this.change(() => putJson('private', { show }));
	}

	/** Shows private projects for `minutes`. */
	reveal(minutes = REVEAL_MINUTES) {
		return this.change(() => postJson('private/reveal', { minutes }));
	}

	/** Ends a reveal now. */
	hide() {
		return this.change(() => del('private/reveal'));
	}

	/** Shift P: a reveal when hidden, its end when revealing. */
	toggle() {
		if (this.view?.shared_token || this.view?.show) return;
		return this.revealing ? this.hide() : this.reveal();
	}

	private async change(send: () => Promise<unknown>) {
		// NOTE: Shift P and the palette come here too: said, and nothing asked of the hub
		const denied = access.why('private:view');
		if (denied !== undefined) return void (this.error = denied);
		this.busy = true;
		try {
			await send();
			this.reread();
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else this.error = (e as Error).message;
			this.busy = false;
		}
	}

	/** Reads every page again for what the device sees now; a private
	 * project's own page, about to go out of sight, leaves for the overview. */
	private reread() {
		const path = decodeURIComponent(location.pathname);
		const own = this.view?.projects.some((p) => path === `/projects/${p.workspace}/${p.project}`);
		if (own) location.assign('/projects');
		else location.reload();
	}

	/** Counts a reveal down, and reloads once it ran out. */
	private tick() {
		if (this.#timer) clearInterval(this.#timer);
		this.#timer = null;
		if (!this.revealing) return;
		this.#timer = setInterval(() => {
			this.now = Date.now();
			if (!this.revealing) {
				clearInterval(this.#timer!);
				this.#timer = null;
				this.reread();
			}
		}, 5_000);
	}
}

export const privacy = new Privacy();
