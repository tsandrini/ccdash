// The last word of an order over sessions: the start, the id, the machine,
// so sessions with equal times keep their places whatever order the hub
// sent them in.

import type { Session } from './api/types';

// NOTE: not `localeCompare`: the same on every device
const plain = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** The session started first comes first; never 0 for two sessions. */
export const older = (a: Session, b: Session): number =>
	a.started_at - b.started_at || plain(a.id, b.id) || plain(a.host, b.host);
