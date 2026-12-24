// The hub's API: bearer token from `#token=` (pairing) kept in
// localStorage, JSON helpers, `Unauthorized` for a rejected token and
// `Forbidden` for one that lacks a permission (`errors.ts`).

import { browser } from '$app/env';
import { activity } from '../activity.svelte';
import { DEV_KEY_HEADER } from '../dev-key';
import { Forbidden, refusal, Unauthorized } from './errors';

export { ApiError, Forbidden, Unauthorized } from './errors';

const TOKEN_KEY = 'ccdash.token';

let devKeySigned = false;
let devKeyRefused = false;

/** Whether the dev server signed the last request with its key
 * (`just live`): the hub then answers for that key, whatever token
 * this browser holds. */
export const signedByDevKey = () => devKeySigned;

/** Whether the hub refused the key the dev server signs this machine's
 * requests with (`just live`): no token typed here would change it. */
export const refusedDevKey = () => devKeyRefused;

export const token = () => (browser ? (localStorage.getItem(TOKEN_KEY) ?? '') : '');

export const setToken = (value: string) => localStorage.setItem(TOKEN_KEY, value);

/** After this device's token was revoked: the shell asks for a new one. */
export const clearToken = () => localStorage.removeItem(TOKEN_KEY);

/** A bare token, or the token from a pasted `ccdash url` link. */
export function tokenFrom(text: string): string {
	const match = text.match(/token=([^&\s#]+)/);
	return (match ? decodeURIComponent(match[1]) : text).trim();
}

let forbidden = () => {};

/** What to do after the hub refused a request for a missing permission:
 * what the panel believes this token may do is out of date
 * (`access.svelte.ts`). */
export const onForbidden = (then: () => void) => (forbidden = then);

let quiet = false;

/**
 * Runs `work` without the activity line (`ActivityBar`): for what nobody
 * waits for, a poll or a refresh the stream asked for.
 *
 * @param work - What to run. NOTE: only the requests it makes before its
 *   first `await` are quiet; one after that is wrapped by itself.
 * @returns What `work` returns.
 *
 * @example
 * setInterval(() => background(load), POLL_MS)
 */
export function background<T>(work: () => T): T {
	const before = quiet;
	quiet = true;
	try {
		return work();
	} finally {
		quiet = before;
	}
}

export async function api(path: string, init: RequestInit = {}): Promise<Response> {
	const answer = fetch(`/api/v1/${path}`, {
		...init,
		headers: { ...init.headers, Authorization: `Bearer ${token()}` }
	});
	const res = await (quiet ? answer : activity.track(answer));
	devKeySigned = res.headers.has(DEV_KEY_HEADER);
	if (res.status === 401) {
		devKeyRefused = devKeySigned;
		throw new Unauthorized();
	}
	if (!res.ok) {
		const refused = refusal(res.status, await res.text(), `${res.status} ${res.statusText}`);
		if (refused instanceof Forbidden) forbidden();
		throw refused;
	}
	return res;
}

export const getJson = async <T>(path: string): Promise<T> => (await api(path)).json();

const withBody = (method: string, body: unknown): RequestInit => ({
	method,
	headers: { 'Content-Type': 'application/json' },
	body: JSON.stringify(body)
});

export const postJson = async <T>(path: string, body: unknown): Promise<T> =>
	(await api(path, withBody('POST', body))).json();

export const putJson = async <T>(path: string, body: unknown): Promise<T> =>
	(await api(path, withBody('PUT', body))).json();

export const patchJson = async <T>(path: string, body: unknown): Promise<T> =>
	(await api(path, withBody('PATCH', body))).json();

export const deleteJson = async <T>(path: string, body: unknown): Promise<T> =>
	(await api(path, withBody('DELETE', body))).json();

export const del = async <T>(path: string): Promise<T> =>
	(await api(path, { method: 'DELETE' })).json();

/** `?a=1&b=2` from defined values only; nothing when there is none. */
export function query(params: Record<string, string | number | undefined | null>): string {
	const q = new URLSearchParams();
	for (const [k, v] of Object.entries(params)) {
		if (v !== undefined && v !== null && v !== '') q.set(k, String(v));
	}
	const s = q.toString();
	return s ? `?${s}` : '';
}
