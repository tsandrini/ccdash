// The part of a film that needs the video library: which kinds of file
// this browser can encode, and the encoder and file a film's frames go
// into. Only `graph-film.ts` loads it, when a film is first asked for.
import {
	BufferTarget,
	CanvasSource,
	Mp4OutputFormat,
	Output,
	Quality,
	WebMOutputFormat,
	canEncodeVideo,
	getFirstEncodableVideoCodec
} from 'mediabunny';
import type { Film, FilmKind } from './graph-film';

/** What a file of each kind is encoded as, the one most players take first. */
const CODECS = { mp4: ['avc'], webm: ['vp9', 'vp8'] } as const;
const KINDS: FilmKind[] = [
	{ ext: 'mp4', label: 'MP4' },
	{ ext: 'webm', label: 'WebM' }
];
/** How far apart the frames are that a player can jump to, in seconds. */
const KEY_FRAME_S = 2;

/**
 * The kinds of video file this browser has an encoder for.
 *
 * @returns MP4 first: most players take it.
 */
export async function kinds(): Promise<FilmKind[]> {
	const can: FilmKind[] = [];
	for (const kind of KINDS) {
		for (const codec of CODECS[kind.ext]) {
			if (await canEncodeVideo(codec)) {
				can.push(kind);
				break;
			}
		}
	}
	return can;
}

/**
 * Starts encoding what a canvas shows into a file, a frame at a time.
 *
 * @param canvas - The canvas the frames are painted on; its size is the picture's.
 * @param kind - The kind of file, one of `kinds()`.
 * @param fps - The film's frames a second.
 * @returns The film, to hand frames to.
 * @throws When the browser has no encoder for that kind at that size.
 */
export async function start(canvas: HTMLCanvasElement, kind: FilmKind, fps: number): Promise<Film> {
	const { width, height } = canvas;
	const codec = await getFirstEncodableVideoCodec([...CODECS[kind.ext]], { width, height });
	if (!codec) throw new Error(`it has no ${kind.label} encoder for ${width} × ${height}`);
	const format =
		kind.ext === 'mp4' ? new Mp4OutputFormat({ fastStart: 'in-memory' }) : new WebMOutputFormat();
	const output = new Output({ format, target: new BufferTarget() });
	const source = new CanvasSource(canvas, {
		codec,
		// NOTE: thin lines and small text on a flat ground smear at less
		quality: new Quality('very-high'),
		keyFrameInterval: KEY_FRAME_S,
		latencyMode: 'quality'
	});
	output.addVideoTrack(source, { frameRate: fps });
	await output.start();
	let frames = 0;
	return {
		async frame() {
			await source.add(frames / fps, 1 / fps);
			frames++;
		},
		async finish() {
			await output.finalize();
			const { buffer } = output.target;
			if (!buffer) throw new Error('the file came out empty');
			return new Blob([buffer], { type: format.mimeType });
		},
		cancel: () => output.cancel()
	};
}
