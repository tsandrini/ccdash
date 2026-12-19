// What a canvas paints of the note graph: its backdrop (under the live
// view, 2D and 3D alike), and a film's frames (the 2D graph as its view
// shows it, the caption). The theme's colours come in as numbers: a
// canvas takes no `var()`, and a colour mixed with transparency needs its
// channels. The painters are pure: the same arguments paint the same
// picture.

import type { GraphBackdrop, GraphBackdropKind } from './prefs.svelte';

// --- colours -------------------------------------------------------------------

export type Rgb = [number, number, number];
/** The colours a backdrop is painted in. */
export type BackdropInk = { ground: Rgb; ink: Rgb; accent: Rgb };

let pen: CanvasRenderingContext2D | null | undefined;

/**
 * A CSS colour as its red, green and blue, as the page resolves it now.
 *
 * @param css - Any colour the page knows: `var(--card)`, `oklch(…)`, a name.
 * @returns The channels, 0 to 255; black where there is no canvas.
 */
export function rgbOf(css: string): Rgb {
	if (pen === undefined) {
		const canvas = document.createElement('canvas');
		canvas.width = canvas.height = 1;
		pen = canvas.getContext('2d', { willReadFrequently: true });
	}
	if (!pen) return [0, 0, 0];
	const probe = document.createElement('i');
	probe.style.color = css;
	document.body.append(probe);
	const value = getComputedStyle(probe).color;
	probe.remove();
	pen.clearRect(0, 0, 1, 1);
	pen.fillStyle = value;
	pen.fillRect(0, 0, 1, 1);
	const [r, g, b] = pen.getImageData(0, 0, 1, 1).data;
	return [r, g, b];
}

/** A colour for a canvas, at an opacity. */
export const rgba = ([r, g, b]: Rgb, alpha = 1) => `rgba(${r},${g},${b},${alpha})`;

/** The backdrop's colours in the theme the page is in now. */
export const backdropInk = (): BackdropInk => ({
	ground: rgbOf('var(--card)'),
	ink: rgbOf('var(--foreground)'),
	accent: rgbOf('var(--seq-5)')
});

// --- the backdrop --------------------------------------------------------------

/** The backdrops there are, with the names the panel shows. */
export const BACKDROPS: [GraphBackdropKind, string][] = [
	['plain', 'Plain'],
	['dots', 'Dots'],
	['grid', 'Grid'],
	['glow', 'Glow'],
	['stars', 'Stars']
];

/** A fixed sequence of numbers from 0 to 1 (mulberry32): the stars stay
 * where they are from one paint to the next. */
function sequence(seed: number): () => number {
	return () => {
		seed = (seed + 0x6d2b79f5) | 0;
		let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
		t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

/** A soft round light at a point, fading to nothing at `radius`. */
function light(
	ctx: CanvasRenderingContext2D,
	x: number,
	y: number,
	radius: number,
	colour: BackdropInk['accent'],
	alpha: number
) {
	const fade = ctx.createRadialGradient(x, y, 0, x, y, radius);
	fade.addColorStop(0, rgba(colour, alpha));
	fade.addColorStop(1, rgba(colour, 0));
	ctx.fillStyle = fade;
	ctx.fillRect(x - radius, y - radius, radius * 2, radius * 2);
}

/**
 * Paints a backdrop over the whole of a canvas.
 *
 * @param ctx - The canvas, in the units `width` and `height` are in.
 * @param width - How wide the picture is.
 * @param height - How tall.
 * @param look - Which backdrop, and how strongly (0 to 1).
 * @param ink - The colours: the ground, what is drawn on it, a tint.
 */
export function paintBackdrop(
	ctx: CanvasRenderingContext2D,
	width: number,
	height: number,
	look: GraphBackdrop,
	ink: BackdropInk
): void {
	const strength = Math.max(0, Math.min(1, look.strength));
	ctx.save();
	ctx.fillStyle = rgba(ink.ground);
	ctx.fillRect(0, 0, width, height);
	switch (look.kind) {
		case 'dots': {
			const gap = 22;
			ctx.fillStyle = rgba(ink.ink, 0.08 + 0.42 * strength);
			for (let y = gap / 2; y < height; y += gap)
				for (let x = gap / 2; x < width; x += gap) ctx.fillRect(x, y, 1.5, 1.5);
			break;
		}
		case 'grid': {
			const line = (gap: number, alpha: number) => {
				ctx.strokeStyle = rgba(ink.ink, alpha);
				ctx.lineWidth = 1;
				ctx.beginPath();
				// NOTE: on the half pixel, so a line is one pixel wide
				for (let x = 0.5; x < width; x += gap) {
					ctx.moveTo(x, 0);
					ctx.lineTo(x, height);
				}
				for (let y = 0.5; y < height; y += gap) {
					ctx.moveTo(0, y);
					ctx.lineTo(width, y);
				}
				ctx.stroke();
			};
			line(28, 0.03 + 0.12 * strength);
			line(140, 0.06 + 0.22 * strength);
			break;
		}
		case 'glow': {
			const reach = Math.max(width, height);
			light(ctx, width * 0.5, height * 0.5, reach * 0.62, ink.accent, 0.08 + 0.4 * strength);
			light(ctx, width * 0.18, height * 0.2, reach * 0.4, ink.ink, 0.02 + 0.1 * strength);
			break;
		}
		case 'stars': {
			const next = sequence(7);
			const reach = Math.max(width, height);
			light(ctx, width * 0.3, height * 0.35, reach * 0.45, ink.accent, 0.05 + 0.2 * strength);
			light(ctx, width * 0.78, height * 0.72, reach * 0.35, ink.accent, 0.04 + 0.14 * strength);
			const count = Math.round(((width * height) / 5200) * (0.35 + 1.3 * strength));
			for (let i = 0; i < count; i++) {
				const x = next() * width;
				const y = next() * height;
				const size = 0.4 + next() ** 3 * 1.7;
				ctx.fillStyle = rgba(ink.ink, 0.2 + 0.75 * next());
				ctx.beginPath();
				ctx.arc(x, y, size, 0, Math.PI * 2);
				ctx.fill();
			}
			break;
		}
		default:
			break;
	}
	ctx.restore();
}

// --- the 2D graph on a canvas ------------------------------------------------

/** What the 2D view shows at one moment, in the pixels of the view; the
 * colours are CSS colours, as the view uses them. */
export type FilmScene = {
	width: number;
	height: number;
	hulls: { points: [number, number][]; colour: string }[];
	lines: {
		x1: number;
		y1: number;
		x2: number;
		y2: number;
		colour: string;
		opacity: number;
		width: number;
		dash: number[];
	}[];
	dots: {
		x: number;
		y: number;
		r: number;
		colour: string;
		opacity: number;
		/** A progress entry: drawn as a diamond. */
		diamond: boolean;
		/** A ring around it, in this colour. */
		ring: string | null;
		/** A soft disc under it: it has just appeared. */
		halo: boolean;
	}[];
	labels: { x: number; y: number; text: string; opacity: number }[];
};

/** CSS colours as numbers, each resolved once: a frame asks for the same
 * few colours a thousand times. */
export function inkWell(): (css: string) => Rgb {
	const known = new Map<string, Rgb>();
	return (css) => {
		let rgb = known.get(css);
		if (!rgb) known.set(css, (rgb = rgbOf(css)));
		return rgb;
	};
}

/**
 * How a view of one size goes into a picture of another: as large as it
 * fits, in the middle.
 *
 * @returns The factor, and where the view's corner lands.
 */
export function fitted(
	from: { width: number; height: number },
	width: number,
	height: number
): { scale: number; x: number; y: number } {
	const scale = Math.min(width / Math.max(1, from.width), height / Math.max(1, from.height));
	return { scale, x: (width - from.width * scale) / 2, y: (height - from.height * scale) / 2 };
}

/**
 * Paints the 2D graph as its view shows it.
 *
 * @param ctx - The picture, `width` by `height`.
 * @param scene - What the view shows.
 * @param ink - CSS colours as numbers (`inkWell`).
 * @param font - The page's font family.
 */
export function paintScene(
	ctx: CanvasRenderingContext2D,
	scene: FilmScene,
	width: number,
	height: number,
	ink: (css: string) => Rgb,
	font: string
): void {
	const { scale, x, y } = fitted(scene, width, height);
	const ground = ink('var(--card)');
	ctx.save();
	// NOTE: not clipped to the view: a wider picture shows what lies beside it
	ctx.translate(x, y);
	ctx.scale(scale, scale);
	ctx.lineJoin = 'round';
	for (const hull of scene.hulls) {
		// NOTE: the stroke only outside the shape, or the two would add up where they overlap
		const whole = new Path2D();
		hull.points.forEach(([px, py], i) => (i ? whole.lineTo(px, py) : whole.moveTo(px, py)));
		whole.closePath();
		const outside = new Path2D();
		outside.rect(-x / scale, -y / scale, width / scale, height / scale);
		outside.addPath(whole);
		ctx.globalAlpha = 0.13;
		ctx.fillStyle = ctx.strokeStyle = rgba(ink(hull.colour));
		ctx.lineWidth = 34;
		ctx.fill(whole);
		ctx.save();
		ctx.clip(outside, 'evenodd');
		ctx.stroke(whole);
		ctx.restore();
	}
	ctx.globalAlpha = 1;
	for (const l of scene.lines) {
		ctx.strokeStyle = rgba(ink(l.colour), l.opacity);
		ctx.lineWidth = l.width;
		ctx.setLineDash(l.dash);
		ctx.beginPath();
		ctx.moveTo(l.x1, l.y1);
		ctx.lineTo(l.x2, l.y2);
		ctx.stroke();
	}
	ctx.setLineDash([]);
	for (const d of scene.dots) {
		ctx.globalAlpha = d.opacity;
		const colour = ink(d.colour);
		if (d.halo) {
			ctx.fillStyle = rgba(colour, 0.25);
			ctx.strokeStyle = rgba(colour);
			ctx.lineWidth = 1.5;
			ctx.beginPath();
			ctx.arc(d.x, d.y, d.r + 5, 0, Math.PI * 2);
			ctx.fill();
			ctx.stroke();
		} else if (d.ring) {
			ctx.strokeStyle = rgba(ink(d.ring));
			ctx.lineWidth = d.ring === 'var(--primary)' ? 2 : 1.5;
			ctx.beginPath();
			ctx.arc(d.x, d.y, d.r + (d.ring === 'var(--primary)' ? 4 : 3.5), 0, Math.PI * 2);
			ctx.stroke();
		}
		ctx.fillStyle = rgba(colour);
		ctx.strokeStyle = rgba(ground);
		ctx.beginPath();
		if (d.diamond) {
			ctx.lineWidth = 1.5;
			const reach = d.r * Math.SQRT2;
			ctx.moveTo(d.x, d.y - reach);
			ctx.lineTo(d.x + reach, d.y);
			ctx.lineTo(d.x, d.y + reach);
			ctx.lineTo(d.x - reach, d.y);
			ctx.closePath();
		} else {
			ctx.lineWidth = 2;
			ctx.arc(d.x, d.y, d.r, 0, Math.PI * 2);
		}
		ctx.fill();
		ctx.stroke();
	}
	ctx.font = `10px ${font}`;
	ctx.textAlign = 'center';
	ctx.textBaseline = 'alphabetic';
	ctx.lineWidth = 3;
	ctx.strokeStyle = rgba(ground);
	ctx.fillStyle = rgba(ink('var(--foreground)'));
	for (const label of scene.labels) {
		ctx.globalAlpha = label.opacity;
		ctx.strokeText(label.text, label.x, label.y);
		ctx.fillText(label.text, label.x, label.y);
	}
	ctx.restore();
}

// --- the caption ---------------------------------------------------------------

/** What a film says about itself over the picture. */
export type Caption = {
	/** The film's title; empty for none. */
	title: string;
	/** The day the growth has reached; null for none. */
	date: string | null;
	/** How much there is by then; null for none. */
	counts: string | null;
	/** How far the growth is, 0 to 1. */
	progress: number;
};

/**
 * Paints a film's caption: the title at the top, the day and the counts at
 * the bottom, a line for how far the growth is.
 *
 * @param ctx - The picture, `width` by `height`.
 * @param caption - What to say.
 * @param ink - The theme's colours.
 * @param font - The page's font family.
 */
export function paintCaption(
	ctx: CanvasRenderingContext2D,
	width: number,
	height: number,
	caption: Caption,
	ink: BackdropInk,
	font: string
): void {
	const unit = Math.min(width, height) / 100;
	const edge = unit * 5;
	ctx.save();
	ctx.textAlign = 'left';
	ctx.lineJoin = 'round';
	const write = (
		text: string,
		x: number,
		y: number,
		size: number,
		weight: number,
		alpha: number
	) => {
		ctx.font = `${weight} ${size}px ${font}`;
		ctx.lineWidth = size * 0.3;
		ctx.strokeStyle = rgba(ink.ground, 0.85);
		ctx.fillStyle = rgba(ink.ink, alpha);
		ctx.strokeText(text, x, y);
		ctx.fillText(text, x, y);
	};
	if (caption.title) {
		ctx.textBaseline = 'top';
		write(caption.title, edge, edge, unit * 4.4, 650, 1);
	}
	ctx.textBaseline = 'alphabetic';
	let line = height - edge - unit * 1.2;
	if (caption.counts) {
		write(caption.counts, edge, line, unit * 2.6, 400, 0.7);
		line -= unit * 4;
	}
	if (caption.date) write(caption.date, edge, line, unit * 5.2, 650, 1);
	const bar = unit * 0.7;
	ctx.fillStyle = rgba(ink.ink, 0.15);
	ctx.fillRect(0, height - bar, width, bar);
	ctx.fillStyle = rgba(ink.accent, 0.95);
	ctx.fillRect(0, height - bar, width * Math.max(0, Math.min(1, caption.progress)), bar);
	ctx.restore();
}
