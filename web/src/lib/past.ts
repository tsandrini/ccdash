// Sessions from the hub's catalog of transcripts: their name in a list, and
// where a search matched.

import type { PastSession } from './api/types';

/** A snippet's text in pieces, odd ones matched (`\u0002…\u0003`). */
const MARK_OPEN = String.fromCharCode(2);
const MARK_CLOSE = String.fromCharCode(3);

export const marks = (snippet: string) =>
	snippet.replaceAll(MARK_CLOSE, MARK_OPEN).split(MARK_OPEN);

/** The session's name for lists: its title, else what you asked first. */
export const pastTitle = (s: PastSession) =>
	s.title || s.first_prompt?.split('\n')[0] || `Session ${s.id.slice(0, 8)}`;

/** Why one that belongs to no workspace is not resumed from the panel. */
export const OUTSIDE = 'It ran outside every workspace: resume it in a terminal.';
