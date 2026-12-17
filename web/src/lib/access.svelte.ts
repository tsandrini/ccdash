// What this device's token may do, as the hub answers `GET /me`: asked
// before the pages mount, again at every (re)connect of the stream (the
// hub ends a token's stream when its grant changes) and after any 403.
// Until the hub has answered, nothing is allowed.
//
// A control that writes stays where it is and is switched off with the
// reason. One piece does that everywhere: `needs(code)` gives the
// attributes to spread last on the control, and the `ui/` button takes
// the code as its `needs` prop. An area is given its read code in
// `nav.ts`; the shell says in one line that it is missing instead of
// loading the area. What a token held to some workspaces is kept from,
// whatever it may do, is off the same way with `offBecause(access.held(…))`.
// The words and the attributes are in `access.ts`.

import { offFor, whoIs, whyHeld, whyNot, type Off } from './access';
import { getJson, onForbidden, signedByDevKey, Unauthorized } from './api/client';
import type { Me, Permission } from './api/types';

class Access {
	/** What the hub last said this token is and may do; null until it
	 * answers, and once it refuses the token. */
	me = $state<Me | null>(null);
	/** The first question is on its way: the pages wait for its answer. */
	pending = $state(false);
	/** The dev server signs this machine's requests with a key of its own
	 * (`just panel-live`): `me` is that key, which is not this browser's
	 * to end, whatever token the browser holds. */
	devKey = $state(false);
	#codes = $derived(new Set<Permission>(this.me?.codes));
	#asked = false;
	#asking: Promise<void> | null = null;
	#again = false;

	/** Whether this token holds `code`; false until the hub has said. */
	can(code: Permission): boolean {
		return this.#codes.has(code);
	}

	/** "This key" or "This device", as the hub names the caller in a refusal. */
	get who(): string {
		return whoIs(this.me);
	}

	/** Why what needs `code` is off (`whyNot`); nothing when the token holds it. */
	why(code: Permission): string | undefined {
		return whyNot(this.me, code);
	}

	/** Whether this token is held to some workspaces; false until the hub has said. */
	get limited(): boolean {
		return this.me !== null && this.me.workspaces !== null;
	}

	/** Why a token held to some workspaces does not do `what`, which is the
	 * whole hub's (`whyHeld`); nothing for one that sees every workspace. */
	held(what: string): string | undefined {
		return whyHeld(this.me, what);
	}

	/**
	 * Asks the hub; a call during a question asks once more after it.
	 *
	 * @returns Settles once the hub answered the question on its way, or did not.
	 */
	load(): Promise<void> {
		if (this.#asking) {
			this.#again = true;
			return this.#asking;
		}
		this.pending = !this.#asked;
		this.#asking = this.#ask().finally(() => {
			this.#asked = true;
			this.pending = false;
			this.#asking = null;
			if (this.#again) {
				this.#again = false;
				void this.load();
			}
		});
		return this.#asking;
	}

	async #ask() {
		try {
			this.me = await getJson<Me>('me');
			this.devKey = signedByDevKey();
		} catch (e) {
			// NOTE: a hub that is away says nothing new: what it said last stays
			if (e instanceof Unauthorized) this.me = null;
		}
	}
}

export const access = new Access();

onForbidden(() => void access.load());

/**
 * The attributes that switch a control off while this token lacks `code`
 * (`offFor`). Spread them last, after the control's own `disabled` and
 * `title`.
 *
 * @param code - The permission the control's route needs (the route table
 *   in `crates/hub/src/hub/http.rs`).
 * @param name - The control's own `title` where that is its only name (an
 *   icon): kept as its label, since the reason takes the tooltip.
 * @returns Nothing to spread when the token holds the code.
 *
 * @example
 * <button disabled={busy} onclick={stop} {...needs('sessions:stop')}>Stop</button>
 */
export const needs = (code: Permission, name?: string | null): Off | Record<string, never> =>
	offFor(access.why(code), name);
