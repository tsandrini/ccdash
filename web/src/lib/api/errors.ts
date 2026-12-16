// What a refused request becomes: `Unauthorized` for a token the hub does
// not take, `Forbidden` for one that lacks a permission (403, naming what
// is missing), `ApiError` for the rest. Nothing here touches the browser,
// so the tests read it too.

import type { Denied, Permission } from './types';

export class Unauthorized extends Error {}

/** A rejected request, with the hub's status (409 for a version conflict). */
export class ApiError extends Error {
	status: number;

	constructor(message: string, status: number) {
		super(message);
		this.status = status;
	}
}

/** A request this token may not make: its message names what is missing. */
export class Forbidden extends ApiError {
	/** The permissions the route needs. */
	required: Permission[];
	/** Those of them the token lacks. */
	missing: Permission[];

	constructor(denied: Denied) {
		super(denied.message, 403);
		this.required = denied.required;
		this.missing = denied.missing;
	}
}

const isDenied = (body: unknown): body is Denied =>
	typeof body === 'object' &&
	body !== null &&
	typeof (body as Denied).message === 'string' &&
	Array.isArray((body as Denied).required) &&
	Array.isArray((body as Denied).missing);

/**
 * The error a refused response is.
 *
 * @param status - The response's status.
 * @param text - Its body: the hub's JSON (`{error}`, or for a 403 what is
 *   missing), or whatever a proxy in front answered.
 * @param fallback - What to say when the body says nothing.
 * @returns A `Forbidden` for a 403 that names the missing permissions, an
 *   `ApiError` with the hub's reason otherwise.
 *
 * @example
 * refusal(409, '{"error":"navi is not connected"}', '409 Conflict').message // 'navi is not connected'
 */
export function refusal(status: number, text: string, fallback: string): ApiError {
	let body: unknown;
	try {
		body = JSON.parse(text);
	} catch {
		// NOTE: a proxy's own page is not JSON
	}
	if (status === 403 && isDenied(body)) return new Forbidden(body);
	const said = (body as { error?: unknown } | null | undefined)?.error;
	return new ApiError((typeof said === 'string' && said) || text || fallback, status);
}
