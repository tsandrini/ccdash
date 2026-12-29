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
	/** The "…" it hangs under; none for one at the pointer. */
	button = $state.raw<HTMLElement | null>(null);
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
		this.button = button ?? null;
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
	 * @param button - The "…". What it is about, marked while the menu is
	 *   open, is the element around it that has a context menu.
	 * @param menu - What it offers.
	 */
	under(button: HTMLElement, menu: Menu | null) {
		const of = button.closest<HTMLElement>('[data-has-menu]') ?? button;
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
 * fields, terminals, selected text, a link to something else and a click
 * with Shift keep the browser's own.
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

		/** The link under `target` that is about something else than `menu`. */
		const other = (target: HTMLElement, menu: Menu | null): HTMLElement | null => {
			const link = target.closest<HTMLElement>('a[href]');
			return link && node.contains(link) && link.getAttribute('href') !== menu?.href ? link : null;
		};
		/** The menu a click opens here; null leaves it alone. */
		const menuFor = (e: MouseEvent): Menu | null => {
			const target = e.target as HTMLElement;
			const menu = build();
			// NOTE: a finger that rests on a slider is setting it
			const touch = ['touch', 'pen'].includes((e as PointerEvent).pointerType);
			const ours = isOurs({
				taken: e.defaultPrevented,
				shift: e.shiftKey,
				field: Boolean(target.closest(touch ? `${FIELDS}, [role=slider]` : FIELDS)),
				selected: menus.marks(target),
				elsewhere: other(target, menu) !== null
			});
			return ours && hasItems(menu) ? menu : null;
		};
		const lift = () => {
			clearTimeout(timer);
			timer = undefined;
		};

		function oncontextmenu(e: MouseEvent) {
			lift();
			const menu = menuFor(e);
			if (!menu) return;
			let { clientX: x, clientY: y } = e;
			if (!x && !y) {
				// the menu key, where the browser gives no place
				const box = node.getBoundingClientRect();
				[x, y] = [box.left + 16, box.bottom];
			}
			menus.point(menu, x, y, node);
			e.preventDefault();
			// NOTE: the word a Mac selected by itself; the user's own keeps the browser's menu
			if (selection()?.intersectsNode(e.target as Node)) getSelection()?.removeAllRanges();
		}
		function onpointerdown(e: PointerEvent) {
			if (e.pointerType === 'mouse' || !e.isPrimary) return;
			const target = e.target as HTMLElement;
			if (answered.has(e)) return;
			// NOTE: it inherits the node's `none`, which would leave it without any menu on iOS
			other(target, build())?.style.setProperty('-webkit-touch-callout', 'default');
			if (!menuFor(e)) return;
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

		node.dataset.hasMenu = '';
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
