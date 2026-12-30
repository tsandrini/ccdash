// What the fields of a review write to: the machine whose files they may
// name, and the session the remarks go to.
import { getContext, setContext } from 'svelte';
import type { Session } from '#lib/api/types.js';

export type Field = { host: string; session: Session | null };
const KEY = Symbol('remark-field');

export const provideRemarkField = (at: () => Field) => setContext(KEY, at);
export const remarkField = (): Field | null =>
	getContext<(() => Field) | undefined>(KEY)?.() ?? null;
