// The key `just panel-live` gives the panel's dev server: which requests
// its proxy signs with it. The key itself is in `vite.config.ts` only and
// never reaches the browser; the panel learns no more than that a signed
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
 * signs({ remoteAddress: '127.0.0.1', headers: { host: 'localhost:5173' } }) // true
 * signs({ remoteAddress: '192.168.1.20', headers: { host: '192.168.1.5:5173' } }) // false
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
