// Keys the terminal sends otherwise than xterm.js would.

/**
 * What a key is for the shell where xterm.js's own answer does not do.
 *
 * Ctrl+Backspace is `^W` (cut the word before the cursor): xterm.js sends
 * `^H`, which bash and fish take for a plain Backspace.
 *
 * @param event - The key as the browser reports it.
 * @returns The bytes to send, as text; null leaves the key to xterm.js.
 *
 * @example
 * shellKey(new KeyboardEvent('keydown', { key: 'Backspace', ctrlKey: true })) // '\x17'
 */
export function shellKey(
	event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'metaKey'>
): string | null {
	if (event.key === 'Backspace' && event.ctrlKey && !event.altKey && !event.metaKey) return '\x17';
	return null;
}
