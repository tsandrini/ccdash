// How a machine's collector and the hub stand to each other: the protocol
// numbers they speak, a collector the hub turned away, and the keys of a
// configuration file that its daemon does not know.

import type { HostStatus, HubStatus } from './api/types';

type Host = Pick<HostStatus, 'connected' | 'protocol' | 'refused'>;
type Hub = Pick<HubStatus, 'protocol' | 'min_collector'>;

/** The hub turned the collector's last hello away, and has not welcomed it since. */
export const isRefused = (h: Host) => !h.connected && !!h.refused;

/**
 * Why a refused collector is: "outdated" when it speaks a protocol below
 * what the hub serves, "refused" for anything else (a name the token is
 * not for, a hello the hub cannot read).
 */
export function refusedWord(h: Host, hub: Hub | null | undefined): 'outdated' | 'refused' {
	return h.refused && hub?.min_collector && h.refused.protocol < hub.min_collector
		? 'outdated'
		: 'refused';
}

/**
 * "collector 28, hub 30" when the two speak different numbers; null when
 * they agree, or one of them is not known (a hub or a collector from
 * before the numbers travelled).
 */
export function protocolLine(h: Host, hub: Hub | null | undefined): string | null {
	const theirs = isRefused(h) ? h.refused!.protocol : h.protocol;
	if (!theirs || !hub?.protocol || theirs === hub.protocol) return null;
	return `collector ${theirs}, hub ${hub.protocol}`;
}

/** "`http.lisen`, `stor`" as plain words for a sentence: "http.lisen, stor". */
export const keyList = (keys: string[]) => keys.join(', ');

/**
 * What to say of keys a daemon does not know, null when there are none:
 * the words before and after the command that names them, and the
 * command apart, for a page to set it as code.
 */
export function unknownKeysLine(
	keys: string[] | undefined,
	daemon: 'hub' | 'collector'
): { before: string; command: string; after: string } | null {
	if (!keys?.length) return null;
	const one = keys.length === 1;
	return {
		before:
			`Its configuration file holds ${one ? 'a key' : `${keys.length} keys`} the ${daemon} ` +
			`does not know and ignores: ${keyList(keys)}. A typo, a key in the wrong table, or one ` +
			`of another version of ccdash;`,
		command: `ccdash config check ${daemon} <file>`,
		after: one ? 'names it.' : 'names them.'
	};
}
