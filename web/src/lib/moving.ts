// A session on its way: to another machine, or to a new start on its own.

import type { Session } from './api/types';

/**
 * How far a session is that goes on elsewhere or with something changed.
 *
 * @param s - The session.
 * @returns A line for its card, page and start sheet; null when it is not
 *   on its way.
 */
export function movingNote(s: Pick<Session, 'host' | 'moving'>): string | null {
	if (!s.moving) return null;
	const { to, step } = s.moving;
	if (to === s.host)
		return step === 'stopping' ? 'Restarting: stopping it' : 'Restarting: starting it again';
	return `Moving to ${to}: ${
		{
			stopping: `stopping it on ${s.host}`,
			syncing: 'its files are on their way',
			starting: 'starting it there'
		}[step]
	}`;
}
