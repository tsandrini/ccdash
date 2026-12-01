// A terminal's socket, as the panel speaks it: binary frames are the
// terminal's bytes in both directions, text frames small JSON messages
// (`Control` in the hub's types). What is not understood is ignored, so
// either side may learn new messages first.

import type { Control } from '../api/types';

const encoder = new TextEncoder();

/** What was typed, as xterm hands it over (UTF-16), as bytes for the shell. */
export const typed = (data: string): Uint8Array<ArrayBuffer> => encoder.encode(data);

/** What xterm reports as binary (mouse reports: one byte per character). */
export function binary(data: string): Uint8Array<ArrayBuffer> {
	const bytes = new Uint8Array(data.length);
	for (let i = 0; i < data.length; i++) bytes[i] = data.charCodeAt(i) & 0xff;
	return bytes;
}

/** A control message as its text frame. */
export const control = (message: Control): string => JSON.stringify(message);

/**
 * Reads a text frame.
 *
 * @param text - The frame.
 * @returns The message, or null for one this build does not know.
 *
 * @example
 * parse('{"t":"ready","id":"abc","cols":80,"rows":24,"fresh":true}')?.t // 'ready'
 */
export function parse(text: string): Control | null {
	try {
		const message = JSON.parse(text);
		return message && typeof message.t === 'string' ? (message as Control) : null;
	} catch {
		return null;
	}
}

/** Where a browser opens a shell's socket with its ticket. */
export const socketUrl = (ticket: string) =>
	`${location.origin.replace(/^http/, 'ws')}/terminals/-/ws?ticket=${encodeURIComponent(ticket)}`;

/** WebSocket close codes of a terminal's socket (`terminal::close`). */
export const CLOSE = { gone: 4410, failed: 4502 } as const;
