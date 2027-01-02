// Things dragged within lists and from one to another: an item has
// `data-drag` (its key), a list `data-drop` (its name) and, where items
// stand side by side, `data-across`. A finger scrolls: what a drag does is
// in the menus too.

/** What a hand moves without meaning to, in pixels. */
const SLACK = 6;
/** The items glide to their places: nothing is asked again before. */
const SETTLE_MS = 130;
/** This near the page's edge it scrolls, in pixels. */
const EDGE = 70;

export type Dragged = { key: string; from: string; zone: string; before: string | null };

export class DragList {
	/** What is dragged, and where it would land now. */
	now = $state.raw<Dragged | null>(null);
	#drop: (d: Dragged) => void;
	#may: (key: string, zone: string, from: string) => boolean;
	#end: (() => void) | null = null;

	/**
	 * @param drop - Takes what was let go over a list.
	 * @param may - Whether a list takes it.
	 */
	constructor(
		drop: (d: Dragged) => void,
		may: (key: string, zone: string, from: string) => boolean = () => true
	) {
		this.#drop = drop;
		this.#may = may;
	}

	/**
	 * A list's keys as they would be: the one dragged where it would land.
	 *
	 * @param zone - The list's name.
	 * @param keys - Its keys as they are.
	 */
	show(zone: string, keys: string[]): string[] {
		const d = this.now;
		if (!d) return keys;
		const rest = keys.filter((k) => k !== d.key);
		if (d.zone !== zone) return rest;
		const at = d.before === null ? rest.length : rest.indexOf(d.before);
		return rest.toSpliced(at < 0 ? rest.length : at, 0, d.key);
	}

	/** Put on the element around the lists: `{@attach drag.around}`. */
	around = (root: HTMLElement) => {
		const down = (e: PointerEvent) => this.#down(e);
		const native = (e: DragEvent) => {
			if ((e.target as Element).closest?.('[data-drag]')) e.preventDefault();
		};
		root.addEventListener('pointerdown', down);
		root.addEventListener('dragstart', native);
		return () => {
			root.removeEventListener('pointerdown', down);
			root.removeEventListener('dragstart', native);
			this.#end?.();
		};
	};

	#down(e: PointerEvent) {
		if (e.button !== 0 || e.pointerType === 'touch' || this.#end) return;
		const target = e.target as Element;
		const item = target.closest<HTMLElement>('[data-drag]');
		const home = item?.closest<HTMLElement>('[data-drop]');
		if (!item || !home || target.closest('[data-still], input, textarea')) return;
		const key = item.dataset.drag!;
		const from = home.dataset.drop!;
		const box = item.getBoundingClientRect();
		const hold = { x: e.clientX - box.left, y: e.clientY - box.top };
		const scroller = item.closest('main');
		let ghost: HTMLElement | null = null;
		let at = { x: e.clientX, y: e.clientY };
		let asked = 0;
		let frame = 0;

		const start = () => {
			ghost = item.cloneNode(true) as HTMLElement;
			ghost.removeAttribute('data-drag');
			ghost.classList.add('drag-ghost');
			ghost.style.width = `${box.width}px`;
			ghost.style.height = `${box.height}px`;
			document.body.append(ghost);
			document.documentElement.classList.add('dragging');
			const next = item.nextElementSibling as HTMLElement | null;
			this.now = { key, from, zone: from, before: next?.dataset.drag ?? null };
			const tick = () => {
				if (scroller) {
					const r = scroller.getBoundingClientRect();
					const up = r.top + EDGE - at.y;
					const low = at.y - (r.bottom - EDGE);
					if (up > 0) scroller.scrollTop -= Math.min(up, EDGE) / 4;
					else if (low > 0) scroller.scrollTop += Math.min(low, EDGE) / 4;
				}
				frame = requestAnimationFrame(tick);
			};
			tick();
		};
		const ask = () => {
			const now = this.now;
			if (!now || performance.now() - asked < SETTLE_MS) return;
			const under = document.elementFromPoint(at.x, at.y);
			const zone = under?.closest<HTMLElement>('[data-drop]');
			const name = zone?.dataset.drop;
			if (!zone || !name || !this.#may(key, name, from)) return;
			const over = under!.closest<HTMLElement>('[data-drag]');
			if (over?.dataset.drag === key) return;
			let before: string | null = null;
			if (over) {
				const r = over.getBoundingClientRect();
				const past =
					'across' in zone.dataset ? at.x > r.left + r.width / 2 : at.y > r.top + r.height / 2;
				const next = (el: Element | null): string | null => {
					const k = (el as HTMLElement | null)?.dataset?.drag ?? null;
					return k === key ? next(el!.nextElementSibling) : k;
				};
				before = past ? next(over.nextElementSibling) : over.dataset.drag!;
			} else if (now.zone === name) return;
			if (now.zone === name && now.before === before) return;
			asked = performance.now();
			this.now = { key, from, zone: name, before };
		};
		const move = (m: PointerEvent) => {
			if (m.pointerId !== e.pointerId) return;
			at = { x: m.clientX, y: m.clientY };
			if (!ghost) {
				if (Math.hypot(at.x - e.clientX, at.y - e.clientY) < SLACK) return;
				start();
			}
			ghost!.style.transform = `translate(${at.x - hold.x}px, ${at.y - hold.y}px)`;
			ask();
		};
		const up = (m: PointerEvent) => {
			if (m.pointerId !== e.pointerId) return;
			asked = 0;
			ask();
			const now = this.now;
			end();
			if (!now) return;
			// NOTE: the click that follows is the end of the drag, no click on a link
			const still = (c: MouseEvent) => {
				c.preventDefault();
				c.stopPropagation();
			};
			window.addEventListener('click', still, { capture: true, once: true });
			setTimeout(() => window.removeEventListener('click', still, { capture: true }), 0);
			this.#drop(now);
		};
		const escape = (k: KeyboardEvent) => {
			if (k.key !== 'Escape') return;
			k.stopPropagation();
			end();
		};
		const end = () => {
			cancelAnimationFrame(frame);
			window.removeEventListener('pointermove', move);
			window.removeEventListener('pointerup', up);
			window.removeEventListener('pointercancel', end);
			window.removeEventListener('blur', end);
			window.removeEventListener('keydown', escape, true);
			document.documentElement.classList.remove('dragging');
			ghost?.remove();
			this.#end = null;
			this.now = null;
		};
		this.#end = end;
		window.addEventListener('pointermove', move);
		window.addEventListener('pointerup', up);
		window.addEventListener('pointercancel', end);
		window.addEventListener('blur', end);
		window.addEventListener('keydown', escape, true);
	}
}
