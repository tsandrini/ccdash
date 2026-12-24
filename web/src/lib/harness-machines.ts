// How the hub's instructions and skills stand on the machines, in words: a
// machine has an entry as it is published, is still on its way to it, or
// was held back, by a file of the same name that ccdash did not write, by a
// change made on the machine, or by an error.
import type { HarnessEntry, HarnessOn } from './api/types.ts';

/** How one machine stands to an entry's published version. */
export type OnKind = 'current' | 'behind' | 'taken' | 'changed' | 'failed';

/** The version an entry's machines are to have; null for none. */
const due = (entry: Pick<HarnessEntry, 'published' | 'removed_at'>): number | null =>
	entry.removed_at === null ? (entry.published?.version ?? null) : null;

export function onKind(
	on: HarnessOn,
	entry: Pick<HarnessEntry, 'published' | 'removed_at'>
): OnKind {
	if (on.state !== 'written') return on.state;
	return on.version === due(entry) ? 'current' : 'behind';
}

/** Whether `kind` asks something of the owner: the machine does not get
 * there by itself. */
export const isHeld = (kind: OnKind): boolean =>
	kind === 'taken' || kind === 'changed' || kind === 'failed';

export const ON_LABEL: Record<OnKind, string> = {
	current: 'as published',
	behind: 'on its way',
	taken: 'name taken',
	changed: 'changed there',
	failed: 'not written'
};

/** One machine's line on an entry's page: what lies there, and what the
 * owner can do about it. */
export function onText(
	on: HarnessOn,
	entry: Pick<HarnessEntry, 'published' | 'removed_at' | 'drafts'>
): string {
	const has = on.version !== null ? `version ${on.version}` : 'nothing of it';
	switch (onKind(on, entry)) {
		case 'current':
			return `has version ${on.version}`;
		case 'behind':
			return `has ${has}; version ${due(entry) ?? '?'} is on its way`;
		case 'taken':
			return `${on.why ?? 'a file of that name is there already'}. ccdash leaves it alone: move or delete that file, and this one is written in its place.`;
		case 'changed': {
			const waits = entry.drafts.some(
				(draft) => draft.origin.kind === 'machine' && draft.origin.detail === on.host
			);
			return `${on.why ?? 'it was changed there'}.${waits ? ' The change waits under Drafts.' : ''}`;
		}
		case 'failed':
			return `${on.why ?? 'it could not be written'}. Tried again every minute.`;
	}
}

/** What the list says of an entry's machines: how many have the published
 * version, of how many, and what holds the others back. Null where no
 * machine said anything. */
export function onSummary(
	all: HarnessOn[],
	entry: Pick<HarnessEntry, 'published' | 'removed_at'>
): { label: string; held: OnKind[]; title: string } | null {
	if (!all.length || due(entry) === null) return null;
	const kinds = all.map((on) => onKind(on, entry));
	const current = kinds.filter((kind) => kind === 'current').length;
	return {
		label: `${current} of ${all.length}`,
		held: [...new Set(kinds.filter(isHeld))],
		title: all.map((on, i) => `${on.host}: ${ON_LABEL[kinds[i]]}`).join('\n')
	};
}

/** What the publish dialog says of the machines: when they have it, and
 * the ones that will not. */
export function publishReach(
	all: HarnessOn[],
	entry: Pick<HarnessEntry, 'published' | 'removed_at'>
): string {
	const held = all.filter((on) => isHeld(onKind(on, entry)));
	const now = 'Machines that are on have it within seconds, the others when they come back.';
	if (!held.length) return now;
	const names = held.map((on) => `${on.host} (${ON_LABEL[onKind(on, entry)]})`).join(', ');
	return `${now} Not written on ${names} until that is settled.`;
}
