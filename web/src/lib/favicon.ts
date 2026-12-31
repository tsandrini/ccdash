// The browser tab's icon: ccdash's own, with how many sessions wait for
// you on it, as the Sessions entry has it.

/** The icon as it is served, read once it is first needed. */
let plain: Promise<string> | null = null;
/** What was asked for last: a slow read may come after a newer one. */
let wanted = 0;

/**
 * The icon with a number on it.
 *
 * @param svg - The icon's source, 64 units wide.
 * @param count - What it says; more than nine is "9+".
 * @returns The source with the number in its corner.
 */
export function badged(svg: string, count: number): string {
	const text = count > 9 ? '9+' : String(count);
	const mark =
		`<circle cx="44" cy="20" r="22" fill="#1a1a19"/><circle cx="44" cy="20" r="19" fill="#eb6834"/>` +
		`<text x="44" y="20" dy=".36em" text-anchor="middle" fill="#fff" font-weight="700" ` +
		`font-family="system-ui,sans-serif" font-size="${text.length > 1 ? 23 : 32}">${text}</text>`;
	return svg.replace(/<\/svg>\s*$/, `${mark}</svg>`);
}

/** Shows how many wait on the tab's icon; none is the plain icon. */
export async function showOnTab(count: number): Promise<void> {
	wanted = count;
	const link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
	if (!link) return;
	const own = '/icon.svg';
	if (!count) return void (link.href = own);
	try {
		plain ??= fetch(own).then((r) => (r.ok ? r.text() : Promise.reject(new Error(r.statusText))));
		const svg = badged(await plain, count);
		if (wanted === count) link.href = `data:image/svg+xml,${encodeURIComponent(svg)}`;
	} catch {
		// NOTE: read again with the next number
		plain = null;
	}
}
