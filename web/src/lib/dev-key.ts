// The key `just panel-live` gives the panel's dev server: which requests
// its proxy signs with it, and the ones it answers itself because they
// would end that key. The key itself is in `vite.config.ts` only and never
// reaches the browser; the panel learns no more than that a signed
// request was refused. Nothing here touches the browser or node, so the
// tests read it too.

/** On the hub's answer to a request the dev server signed with its key. */
export const DEV_KEY_HEADER = 'x-ccdash-dev-key';

/** What of a request decides whether it is signed. */
export type Asked = {
	/** The peer's address, as the socket has it. */
	remoteAddress?: string;
	headers: Record<string, string | string[] | undefined>;
};

/** Whether `address` is this machine's own (`127.0.0.0/8`, `::1`). */
export function isLoopback(address: string | undefined): boolean {
	if (!address) return false;
	const plain = address.toLowerCase().replace(/^::ffff:/, '');
	return plain === '::1' || /^127(\.\d{1,3}){3}$/.test(plain);
}

/** The host of `host[:port]`, an IPv6 one without its brackets. */
const hostname = (host: string) =>
	host
		.toLowerCase()
		.replace(/:\d+$/, '')
		.replace(/^\[(.*)\]$/, '$1');

/**
 * Whether the dev server signs a request with its key: only one that this
 * machine's own browser or program made to the dev server itself.
 *
 * @param request - The peer's address and the request's headers.
 * @returns False for a peer that is not loopback; for what a proxy on
 *   this machine passes on for someone else (`X-Forwarded-For`,
 *   `Forwarded`, `X-Real-IP`); for a name that is not this machine's (a
 *   foreign name resolving to loopback); and for a request another site's
 *   page makes (`Sec-Fetch-Site`, `Origin`), which would otherwise act
 *   with the key.
 *
 * @example
 * signs({ remoteAddress: '127.0.0.1', headers: { host: 'localhost:5180' } }) // true
 * signs({ remoteAddress: '192.168.1.20', headers: { host: '192.168.1.5:5180' } }) // false
 */
export function signs(request: Asked): boolean {
	const header = (name: string) => {
		const value = request.headers[name];
		return Array.isArray(value) ? value.join(',') : value;
	};
	if (!isLoopback(request.remoteAddress)) return false;
	if (header('x-forwarded-for') || header('forwarded') || header('x-real-ip')) return false;
	const host = header('host');
	if (!host) return false;
	const name = hostname(host);
	if (name !== 'localhost' && !name.endsWith('.localhost') && !isLoopback(name)) return false;
	const site = header('sec-fetch-site');
	if (site && site !== 'same-origin' && site !== 'none') return false;
	const origin = header('origin');
	if (origin && origin.replace(/^https?:\/\//i, '').toLowerCase() !== host.toLowerCase())
		return false;
	return true;
}

/** What the dev server answers (409) in the place of the hub to a request
 * that would end its own key. */
export const KEEPS_ITS_KEY =
	"the dev server's key is ended in the hub's Devices settings, not from here";

/** What it answers (502) to a Revoke while the hub has not yet told it
 * which token its key is: it cannot tell the row from its own. */
export const KEY_NOT_KNOWN =
	'the dev server could not ask the hub which token its key is, so it revokes none: try again';

/**
 * The path a request's target comes to once a proxy in front of the hub
 * has read it: without its query, percent signs decoded, slashes merged,
 * dot segments taken out, no slash at its end.
 */
function pathOf(url: string): string {
	let path = url.replace(/[?#].*$/, '');
	try {
		path = decodeURIComponent(path);
	} catch {
		// NOTE: not percent-encoding: taken as written
	}
	const segments: string[] = [];
	for (const segment of path.split('/')) {
		if (segment === '..') segments.pop();
		else if (segment && segment !== '.') segments.push(segment);
	}
	return `/${segments.join('/')}`;
}

/**
 * The token a request asks the hub to revoke by its id
 * (`DELETE /api/v1/tokens/{id}`, a row's Revoke).
 *
 * @param request - The method and the target, as the dev server got them.
 * @returns The id in plain digits, as the hub reads it: the same route
 *   written another way (`pathOf`) and the same number written another
 *   way (a plus sign, zeros before it) come to the same. Null for any
 *   other request, and for an id that is no number.
 *
 * @example
 * revokedId({ method: 'DELETE', url: '/api/v1/tokens/%2B07?x=1' }) // '7'
 */
export function revokedId(request: { method?: string; url?: string }): string | null {
	if (request.method?.toUpperCase() !== 'DELETE') return null;
	const id = pathOf(request.url ?? '').match(/^\/api\/v1\/tokens\/\+?0*(\d+)$/)?.[1];
	return id ?? null;
}

/**
 * Whether a request asks the hub to end the token it comes with: Sign out
 * (`DELETE /api/v1/me`), or a Revoke of that token's own row
 * (`DELETE /api/v1/tokens/{id}`).
 *
 * @param request - The method and the target, as the dev server got them.
 * @param own - The id of the token the request comes with, as the hub
 *   names it in `GET /me`; none for a token without a row (the hub's
 *   configured one).
 * @returns True also for the same route written another way (a query, a
 *   slash more, a percent sign), which a proxy in front of the hub may
 *   take for it.
 */
export function endsOwnToken(
	request: { method?: string; url?: string },
	own?: number | null
): boolean {
	if (request.method?.toUpperCase() !== 'DELETE') return false;
	if (pathOf(request.url ?? '') === '/api/v1/me') return true;
	return own != null && revokedId(request) === String(own);
}

/** What the dev server does with a request to the API. */
export type Verdict = 'sign' | 'pass' | 'refuse';

/**
 * What becomes of a request to the API while the dev server holds a key.
 *
 * @param request - The peer's address, the headers, the method and target.
 * @param own - The id of the dev server's key, as the hub names it in
 *   `GET /me`; none for a token without a row (the hub's configured one).
 * @returns `pass` for a request that is not this machine's own (`signs`):
 *   it goes on as it came, with the token of its own browser, whatever it
 *   asks. `refuse` for one the key would sign and that would end that
 *   key (`endsOwnToken`): the dev server answers it itself and the hub
 *   never sees it. `sign` for the rest.
 *
 * @example
 * verdict({ remoteAddress: '127.0.0.1', headers: { host: 'localhost:5180' }, method: 'DELETE', url: '/api/v1/me' }) // 'refuse'
 * verdict({ remoteAddress: '127.0.0.1', headers: { host: 'localhost:5180' }, method: 'DELETE', url: '/api/v1/tokens/7' }, 7) // 'refuse'
 */
export function verdict(
	request: Asked & { method?: string; url?: string },
	own?: number | null
): Verdict {
	if (!signs(request)) return 'pass';
	return endsOwnToken(request, own) ? 'refuse' : 'sign';
}
