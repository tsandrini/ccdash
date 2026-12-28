// The one context menu of the panel: which one is open and where. An
// element gets a right click with `{@attach contextMenu(() => …)}`, a "…"
// opens the same menu with `menus.under(button, …)`; `app/ContextMenu.svelte`,
// mounted once in the shell, draws it, on a phone as a sheet.

import type { Attachment } from 'svelte/attachments';
import { hasItems, isOurs, type Menu } from './menu';

/** How long a finger rests on something to open its menu, and how far it
 * may slip meanwhile. */
const PRESS_MS = 500;
const SLIP_PX = 10;
/** What keeps the browser's own menu wherever it is. */
const FIELDS = 'input, textarea, select, [contenteditable], .xterm, .cm-editor';

/** The touches an element has answered: one further out leaves them alone. */
const answered = new WeakSet<Event>();

type Box = { x: number; y: number; width: number; height: number };

class Menus {
	open = $state(false);
	/** What is open, or was last: it is drawn while it fades. */
	menu = $state.raw<Menu | null>(null);
	/** What it stands beside: a point, or the button that opened it. */
	at = $state.raw<Box>({ x: 0, y: 0, width: 0, height: 0 });
	/** It hangs under a button, else it is at the pointer. */
	hanging = $state(false);
	/** Counts up with every one opened: a second right click is a new menu. */
	turn = $state(0);
	/** What it is about, marked while it is open. */
	of = $state.raw<HTMLElement | null>(null);
	/** What had the focus when it opened, or opened it: it has it back afterwards. */
	from: HTMLElement | null = null;
	/** The press under way has done its work, closed a menu or opened one:
	 * the click it still ends in does nothing. */
	spent = false;
	/** What was selected when the press or the key began. */
	#marked: Range | null = null;

	/** A new press, or a key: nothing is left of the one before. */
	begin() {
		this.spent = false;
		// NOTE: read now: on a Mac a right click selects the word under it before it is told of
		this.#marked = selection();
	}

	/** Whether what was selected when the press began reaches into `target`. */
	marks(target: Node): boolean {
		return this.#marked?.intersectsNode(target) ?? false;
	}

	#show(menu: Menu, at: Box, of: HTMLElement, button?: HTMLElement) {
		this.menu = menu;
		this.at = at;
		this.of = of;
		// NOTE: one opened in the place of another: the focus is in that one
		if (button || !this.open) this.from = button ?? (document.activeElement as HTMLElement | null);
		this.hanging = Boolean(button);
		this.turn += 1;
		this.open = true;
	}

	/**
	 * Opens a menu at a point of the window.
	 *
	 * @returns Whether it had anything to show.
	 */
	point(menu: Menu | null, x: number, y: number, of: HTMLElement): boolean {
		if (!hasItems(menu)) return false;
		this.#show(menu, { x, y, width: 0, height: 0 }, of);
		return true;
	}

	/**
	 * Opens a menu under a button.
	 *
	 * @param button - The "…".
	 * @param menu - What it offers.
	 * @param of - What it is about, marked while the menu is open.
	 */
	under(button: HTMLElement, menu: Menu | null, of: HTMLElement = button) {
		if (hasItems(menu)) this.#show(menu, button.getBoundingClientRect(), of, button);
	}
}

export const menus = new Menus();

/** What is selected on the page now, if anything. */
function selection(): Range | null {
	const now = getSelection();
	return now && !now.isCollapsed && now.rangeCount ? now.getRangeAt(0).cloneRange() : null;
}

/**
 * Gives an element a context menu: on a right click, on the menu key, and
 * where a finger rests on it. The innermost element that has one answers;
 * fields, terminals, selected text and a click with Shift keep the
 * browser's own.
 *
 * It must never be the only way to an action: not everyone tries a right
 * click. Offer the same menu behind a "…" too, or what is in it on the
 * page the thing leads to.
 *
 * @param build - What can be done now, asked when it opens; null leaves the
 *   click to an element further out, or to the browser.
 *
 * @example
 * <a href="/sessions/{s.id}" {@attach contextMenu(() => sessionMenu(s))}>…</a>
 */
export function contextMenu(build: () => Menu | null): Attachment<HTMLElement> {
	return (node) => {
		let timer: ReturnType<typeof setTimeout> | undefined;
		let from = { x: 0, y: 0 };

		const ours = (e: MouseEvent) => {
			const target = e.target as HTMLElement;
			return isOurs({
				taken: e.defaultPrevented,
				shift: e.shiftKey,
				field: Boolean(target.closest(FIELDS)),
				selected: menus.marks(target)
			});
		};
		const lift = () => {
			clearTimeout(timer);
			timer = undefined;
		};

		function oncontextmenu(e: MouseEvent) {
			lift();
			if (!ours(e)) return;
			let { clientX: x, clientY: y } = e;
			if (!x && !y) {
				// the menu key, where the browser gives no place
				const box = node.getBoundingClientRect();
				[x, y] = [box.left + 16, box.bottom];
			}
			if (!menus.point(build(), x, y, node)) return;
			e.preventDefault();
			// NOTE: the word a Mac selected by itself; the user's own selection is not here (`ours`)
			if (selection()?.intersectsNode(e.target as Node)) getSelection()?.removeAllRanges();
		}
		function onpointerdown(e: PointerEvent) {
			if (e.pointerType === 'mouse' || !e.isPrimary) return;
			if (answered.has(e) || !ours(e) || !hasItems(build())) return;
			answered.add(e);
			from = { x: e.clientX, y: e.clientY };
			lift();
			timer = setTimeout(() => {
				if (menus.point(build(), from.x, from.y, node)) menus.spent = true;
			}, PRESS_MS);
		}
		function onpointermove(e: PointerEvent) {
			if (timer && Math.hypot(e.clientX - from.x, e.clientY - from.y) > SLIP_PX) lift();
		}

		// NOTE: iOS would show its own preview of a link over the menu, or select the text under the finger
		node.style.setProperty('-webkit-touch-callout', 'none');
		if (matchMedia('(pointer: coarse)').matches)
			for (const name of ['user-select', '-webkit-user-select'])
				node.style.setProperty(name, 'none');
		node.addEventListener('contextmenu', oncontextmenu);
		node.addEventListener('pointerdown', onpointerdown);
		node.addEventListener('pointermove', onpointermove);
		node.addEventListener('pointerup', lift);
		node.addEventListener('pointercancel', lift);
		return () => {
			lift();
			node.removeEventListener('contextmenu', oncontextmenu);
			node.removeEventListener('pointerdown', onpointerdown);
			node.removeEventListener('pointermove', onpointermove);
			node.removeEventListener('pointerup', lift);
			node.removeEventListener('pointercancel', lift);
		};
	};
}
