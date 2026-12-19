// A film of the note graph growing, made frame by frame: every frame is
// painted on a canvas (the backdrop, the graph as its view paints it, a
// caption), handed to the browser's own video encoder and written into a
// file. The film waits for each frame, so it is as smooth as its frame
// rate however long a frame takes to paint. Nothing leaves the device.

export type FilmSize = 'hd' | 'full' | 'square' | 'tall';
/** The picture sizes a film can have, in pixels. */
export const FILM_SIZES: Record<FilmSize, { label: string; width: number; height: number }> = {
	hd: { label: '1280 × 720', width: 1280, height: 720 },
	full: { label: '1920 × 1080', width: 1920, height: 1080 },
	square: { label: 'Square', width: 1080, height: 1080 },
	tall: { label: 'Tall', width: 1080, height: 1920 }
};
/** A film's frames a second. */
export const FILM_FPS = 60;

/** A kind of video file the browser can make. */
export type FilmKind = { ext: 'mp4' | 'webm'; label: string };

/** A film in the making. */
export type Film = {
	/** Takes the canvas as it is now as the next frame; resolves when the
	 * film is ready for another. */
	frame(): Promise<void>;
	/** Ends the film and gives its file. */
	finish(): Promise<Blob>;
	/** Gives the film up. */
	cancel(): Promise<void>;
};

/** The part that encodes and writes the file, fetched when a film is first asked for. */
const reel = () => import('./graph-reel');

/**
 * The kinds of video file this browser can make, the one most players
 * take first.
 *
 * @returns None where the browser has no video encoder.
 */
export async function filmKinds(): Promise<FilmKind[]> {
	if (typeof VideoEncoder === 'undefined') return [];
	return (await reel()).kinds();
}

/**
 * Starts a film of what a canvas shows, a frame at a time.
 *
 * @param canvas - The canvas the frames are painted on; its size is the picture's.
 * @param kind - The kind of file, one of `filmKinds()`.
 * @returns The film, to hand frames to.
 * @throws When the browser has no encoder for that kind at that size.
 */
export async function startFilm(canvas: HTMLCanvasElement, kind: FilmKind): Promise<Film> {
	return (await reel()).start(canvas, kind, FILM_FPS);
}

/** Hands a file to the browser to save under a name. */
export function saveFile(blob: Blob, name: string): void {
	const url = URL.createObjectURL(blob);
	const link = document.createElement('a');
	link.href = url;
	link.download = name;
	document.body.append(link);
	link.click();
	link.remove();
	// NOTE: the browser reads the address after the click returns
	setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** A name for a film's file: lower case words of the title, or of the place. */
export function filmName(title: string, place: string, ext: string): string {
	const words = (title || `graph ${place}`)
		.toLowerCase()
		.normalize('NFKD')
		// NOTE: the marks a letter was split from, or they would part the word
		.replace(/\p{M}+/gu, '')
		.replace(/[^a-z0-9]+/g, '-')
		.replace(/^-+|-+$/g, '')
		.slice(0, 60);
	return `${words || 'graph'}.${ext}`;
}
