<script lang="ts">
	// The chat around where you are, small, in a box at its edge: its lines of
	// text, your prompts and its pictures. A click goes there, the frame can be
	// dragged, and hovering says which prompt a place belongs to. The map of a
	// long chat moves along as you scroll.
	import { find } from '#lib/find.svelte.js';
	import { fmtStamp } from '#lib/format.js';
	import { hinted } from '#lib/review-message.js';
	import type { Convo } from './convo.svelte.js';

	let {
		convo,
		scroller,
		content
	}: { convo: Convo; scroller: HTMLElement | null; content: HTMLElement | null } = $props();

	const EDGE = 5;
	/** The most of the chat's height it takes, and the most at all (in px). */
	const SHARE = 0.36;
	const TALLEST = 300;
	/** The page settles for this long before it is measured again. */
	const REST_MS = 120;

	type Tone = 'text' | 'quiet' | 'bad' | 'code' | 'mine' | 'on';
	/** A place in a piece of the chat, from the piece's corner, in the chat's pixels. */
	type Mark = { x: number; y: number; w: number; h: number; tone: Tone; img?: HTMLImageElement };
	type Piece = { el: HTMLElement; top: number; height: number; width: number; marks: Mark[] };

	let canvas = $state<HTMLCanvasElement | null>(null);
	/** The box's height: a short chat's map is shorter; 0 when all of it shows anyway. */
	let tall = $state(0);
	let pieces: Piece[] = [];
	let known = new WeakMap<HTMLElement, Piece>();
	/** The map's scale, how far it is moved up, and the frame's height. */
	let scale = 0.1;
	let shift = 0;
	let frame = 0;
	let drag: { y: number; top: number } | null = null;
	let hint = $state<{ y: number; at: number; text: string } | null>(null);

	function marksOf(el: HTMLElement): Mark[] {
		const box = el.getBoundingClientRect();
		const marks: Mark[] = [];
		const add = (r: DOMRect, tone: Tone, img?: HTMLImageElement) => {
			if (r.width > 1 && r.height > 1)
				marks.push({
					x: r.left - box.left,
					y: r.top - box.top,
					w: r.width,
					h: r.height,
					tone,
					img
				});
		};
		for (const x of el.querySelectorAll('[data-mine]')) add(x.getBoundingClientRect(), 'mine');
		for (const x of el.querySelectorAll('pre')) add(x.getBoundingClientRect(), 'code');
		for (const x of el.querySelectorAll('img')) add(x.getBoundingClientRect(), 'code', x);
		const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
		const range = document.createRange();
		for (let node = walk.nextNode(); node; node = walk.nextNode()) {
			if (!node.nodeValue?.trim()) continue;
			const at = node.parentElement!;
			const tone: Tone = at.closest('[data-mine]')
				? 'on'
				: at.closest('.text-critical')
					? 'bad'
					: at.closest('.text-muted-foreground')
						? 'quiet'
						: 'text';
			range.selectNodeContents(node);
			for (const r of range.getClientRects()) add(r, tone);
		}
		return marks;
	}

	/** Reads where everything is; a piece that kept its size is known. */
	function measure() {
		const chat = content?.querySelector<HTMLElement>('[data-chat]');
		if (!chat || !scroller?.clientHeight) return;
		const from = scroller.getBoundingClientRect().top - scroller.scrollTop;
		const all = [...chat.children] as HTMLElement[];
		pieces = all.map((el, i) => {
			const box = el.getBoundingClientRect();
			const had = known.get(el);
			// NOTE: the last ones still change without growing
			const same =
				had && had.height === box.height && had.width === box.width && i < all.length - 3;
			const piece = {
				el,
				top: box.top - from,
				height: box.height,
				width: box.width,
				marks: same ? had.marks : marksOf(el)
			};
			known.set(el, piece);
			return piece;
		});
		const whole = scroller.scrollHeight * scaleOf();
		const most = Math.min(TALLEST, scroller.clientHeight * SHARE);
		tall = scroller.scrollHeight > scroller.clientHeight + 1 ? Math.min(whole, most) : 0;
		draw();
	}

	const scaleOf = () =>
		((canvas?.clientWidth ?? 0) - 2 * EDGE) / Math.max(1, content?.clientWidth ?? 1);

	function draw() {
		const [c, s] = [canvas, scroller];
		const g = c?.getContext('2d');
		if (!c || !s || !g) return;
		const [w, h] = [c.clientWidth, c.clientHeight];
		const dense = devicePixelRatio || 1;
		if (c.width !== Math.round(w * dense) || c.height !== Math.round(h * dense)) {
			c.width = Math.round(w * dense);
			c.height = Math.round(h * dense);
		}
		g.setTransform(dense, 0, 0, dense, 0, 0);
		g.clearRect(0, 0, w, h);
		const style = getComputedStyle(c);
		const color = (name: string) => style.getPropertyValue(name).trim();
		const [ink, bad, mine, on] = [
			style.color,
			color('--critical'),
			color('--primary'),
			color('--primary-foreground')
		];
		scale = scaleOf();
		const total = s.scrollHeight * scale;
		const far = Math.max(1, s.scrollHeight - s.clientHeight);
		shift = Math.max(0, total - h) * (s.scrollTop / far);
		frame = s.clientHeight * scale;
		const put = (alpha: number, fill: string, m: Mark, top: number, thin = 1) => {
			g.globalAlpha = alpha;
			g.fillStyle = fill;
			const height = Math.max(1, m.h * scale * thin);
			g.fillRect(EDGE + m.x * scale, top + (m.h * scale - height) / 2, m.w * scale, height);
		};
		for (const p of pieces) {
			const at = p.top * scale - shift;
			if (at > h || at + p.height * scale < 0) continue;
			for (const m of p.marks) {
				const top = at + m.y * scale;
				if (top > h || top + m.h * scale < 0) continue;
				if (m.tone === 'mine') put(1, mine, m, top);
				else if (m.tone === 'code') {
					put(0.07, ink, m, top);
					if (m.img?.complete && m.img.naturalWidth) {
						g.globalAlpha = 0.85;
						g.drawImage(m.img, EDGE + m.x * scale, top, m.w * scale, m.h * scale);
					}
				} else if (m.tone === 'on') put(0.6, on, m, top, 0.4);
				else if (m.tone === 'bad') put(0.9, bad, m, top, 0.5);
				else put(m.tone === 'quiet' ? 0.2 : 0.42, ink, m, top, 0.45);
			}
		}
		// What you search for is marked in it.
		const from = s.getBoundingClientRect().top - s.scrollTop;
		const left = (content?.getBoundingClientRect().left ?? 0) - EDGE / scale;
		g.globalAlpha = 1;
		g.fillStyle = color('--warning');
		if (find.open)
			for (const range of CSS.highlights?.get('chat-find') ?? []) {
				const r = (range as Range).getBoundingClientRect();
				const top = (r.top - from) * scale - shift;
				if (top > -3 && top < h)
					g.fillRect((r.left - left) * scale, top, Math.max(3, r.width * scale), 2.5);
			}
		g.globalAlpha = drag ? 0.16 : 0.09;
		g.fillStyle = ink;
		g.fillRect(0, s.scrollTop * scale - shift, w, frame);
		g.globalAlpha = 1;
	}

	$effect(() => {
		const [s, inner, c] = [scroller, content, canvas];
		if (!s || !inner || !c) return;
		void convo.id;
		known = new WeakMap();
		let timer: ReturnType<typeof setTimeout> | undefined;
		let next = 0;
		const redraw = () => {
			cancelAnimationFrame(next);
			next = requestAnimationFrame(draw);
		};
		const later = () => {
			// NOTE: not put off again by each step of a chat that keeps growing
			timer ??= setTimeout(() => {
				timer = undefined;
				measure();
			}, REST_MS);
		};
		measure();
		const sized = new ResizeObserver(later);
		for (const el of [s, inner, c]) sized.observe(el);
		const looks = new MutationObserver(redraw);
		looks.observe(document.documentElement, { attributes: true });
		s.addEventListener('scroll', redraw, { passive: true });
		inner.addEventListener('load', redraw, true);
		return () => {
			clearTimeout(timer);
			cancelAnimationFrame(next);
			sized.disconnect();
			looks.disconnect();
			s.removeEventListener('scroll', redraw);
			inner.removeEventListener('load', redraw, true);
		};
	});

	$effect(() => {
		void [find.open, find.text];
		// NOTE: its marks are set a moment after what was typed
		const timer = setTimeout(draw, REST_MS);
		return () => clearTimeout(timer);
	});

	const yOf = (e: PointerEvent) => e.clientY - canvas!.getBoundingClientRect().top;
	function down(e: PointerEvent) {
		if (e.button !== 0 || !scroller || !canvas) return;
		e.preventDefault();
		canvas.setPointerCapture(e.pointerId);
		const y = yOf(e);
		const at = scroller.scrollTop * scale - shift;
		if (y < at || y > at + frame)
			scroller.scrollTop = (y + shift) / scale - scroller.clientHeight / 2;
		drag = { y: e.clientY, top: scroller.scrollTop };
		hint = null;
	}
	function move(e: PointerEvent) {
		if (!scroller || !canvas) return;
		if (drag) {
			const track = Math.min(canvas.clientHeight, scroller.scrollHeight * scale) - frame;
			const far = scroller.scrollHeight - scroller.clientHeight;
			if (track > 0) scroller.scrollTop = drag.top + ((e.clientY - drag.y) * far) / track;
			return;
		}
		const y = yOf(e);
		const there = (y + shift) / scale;
		const id = pieces.findLast((p) => p.top <= there && p.el.dataset.ex)?.el.dataset.ex;
		const ex = convo.exchanges.find((x) => String(x.at) === id);
		hint = ex?.prompt
			? {
					y: Math.min(Math.max(8, y - 14), canvas.clientHeight - 64),
					at: ex.at,
					text: hinted(ex.prompt).replace(/\s+/g, ' ').slice(0, 160)
				}
			: null;
	}
	function up() {
		drag = null;
		draw();
	}
</script>

<div
	class="absolute top-1/2 right-4 z-10 w-18 -translate-y-1/2 {tall ? '' : 'invisible'}"
	data-testid="minimap"
	aria-hidden="true"
	onpointerleave={() => (hint = null)}
	onwheel={(e) => scroller?.scrollBy({ top: e.deltaY })}
>
	<canvas
		bind:this={canvas}
		class="block w-full touch-none rounded-md border bg-background/90 text-foreground opacity-80 transition-opacity hover:opacity-100"
		style:height="{tall}px"
		onpointerdown={down}
		onpointermove={move}
		onpointerup={up}
		onpointercancel={up}
	></canvas>
	{#if hint}
		<div
			class="pointer-events-none absolute right-full mr-1.5 w-64 rounded-md border bg-popover px-2 py-1 text-xs text-popover-foreground shadow-md"
			style:top="{hint.y}px"
		>
			<p class="line-clamp-2">{hint.text}</p>
			<p class="text-muted-foreground">{fmtStamp(hint.at)}</p>
		</div>
	{/if}
</div>
