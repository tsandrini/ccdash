// The terminal's colours: background, text and cursor from the panel's own
// tokens, so it sits in every scheme (the wallpaper's too), and a fixed
// ANSI palette per mode, since xterm's defaults are unreadable on a light
// background. xterm wants concrete colours, not `var(…)`: the tokens are
// read off the document.

import type { ITheme } from '@xterm/xterm';

const LIGHT = {
	black: '#1f2937',
	red: '#dc2626',
	green: '#16a34a',
	yellow: '#b45309',
	blue: '#2563eb',
	magenta: '#9333ea',
	cyan: '#0e7490',
	white: '#6b7280',
	brightBlack: '#4b5563',
	brightRed: '#ef4444',
	brightGreen: '#22c55e',
	brightYellow: '#d97706',
	brightBlue: '#3b82f6',
	brightMagenta: '#a855f7',
	brightCyan: '#0891b2',
	brightWhite: '#111827'
};

const DARK = {
	black: '#374151',
	red: '#f87171',
	green: '#4ade80',
	yellow: '#facc15',
	blue: '#60a5fa',
	magenta: '#c084fc',
	cyan: '#22d3ee',
	white: '#d1d5db',
	brightBlack: '#6b7280',
	brightRed: '#fca5a5',
	brightGreen: '#86efac',
	brightYellow: '#fde047',
	brightBlue: '#93c5fd',
	brightMagenta: '#d8b4fe',
	brightCyan: '#67e8f9',
	brightWhite: '#f9fafb'
};

/**
 * The theme for the document as it is styled now.
 *
 * @param root - The element whose tokens count (the document's root).
 * @returns An xterm theme.
 */
export function terminalTheme(root: HTMLElement = document.documentElement): ITheme {
	const style = getComputedStyle(root);
	const token = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
	const dark = root.classList.contains('dark');
	return {
		background: token('--card', dark ? '#111' : '#fff'),
		foreground: token('--card-foreground', dark ? '#eee' : '#111'),
		cursor: token('--primary', dark ? '#eee' : '#111'),
		cursorAccent: token('--card', dark ? '#111' : '#fff'),
		selectionBackground: dark ? 'rgba(147, 197, 253, 0.3)' : 'rgba(37, 99, 235, 0.25)',
		...(dark ? DARK : LIGHT)
	};
}

/** Fonts of prompt symbols (Nerd Fonts), used after the panel's own where the device has one. */
const SYMBOLS = "'Symbols Nerd Font Mono', 'Symbols Nerd Font'";

/** The panel's monospace family, as a font list xterm can take. */
export function terminalFont(root: HTMLElement = document.documentElement): string {
	const family = getComputedStyle(root).getPropertyValue('--font-mono').trim();
	return `${family || 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace'}, ${SYMBOLS}`;
}
