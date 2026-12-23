// A still of a video, as a file to attach.

import { stillName } from './player';

const JPEG_QUALITY = 0.92;

/**
 * The frame a video shows now, at the video's own size.
 *
 * @param video - The element; its file is of the page's own origin.
 * @param name - The video's name, for the still's.
 * @returns A JPEG named after the video and the moment, or null while the
 *   video has no frame to show and when the browser cannot draw it.
 */
export async function stillOf(video: HTMLVideoElement, name: string): Promise<File | null> {
	if (video.readyState < HTMLMediaElement.HAVE_CURRENT_DATA || !video.videoWidth) return null;
	const canvas = document.createElement('canvas');
	canvas.width = video.videoWidth;
	canvas.height = video.videoHeight;
	const at = video.currentTime;
	const ctx = canvas.getContext('2d');
	if (!ctx) return null;
	ctx.drawImage(video, 0, 0);
	const blob = await new Promise<Blob | null>((done) =>
		canvas.toBlob(done, 'image/jpeg', JPEG_QUALITY)
	);
	return blob && new File([blob], stillName(name, at), { type: 'image/jpeg' });
}
