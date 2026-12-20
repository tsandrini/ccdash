// What a refused request becomes: `Unauthorized` for a token the hub does
// not take, `Forbidden` for one the hub refuses the request (403: a
// permission it lacks, named; or what reaches past the workspaces it is
// held to, which names none), `ApiError` for the rest. The words shown
// are the hub's own sentence, never put together from the codes. Nothing
// here touches the browser, so the tests read it too.

import type { Denied, Permission } from './types';

export class Unauthorized extends Error {}

/** A rejected request, with the hub's status (409 for a version conflict). */
export class ApiError extends Error {
	status: number;
	/** The hub's answer as JSON, where it was JSON: what a refusal says
	 * beyond its sentence (the version published now, for a publish that
	 * came too late). */
	body: unknown;

	constructor(message: string, status: number, body?: unknown) {
		super(message);
		this.status = status;
		this.body = body;
	}
}

/** A request this token may not make: its message says why, in the hub's words. */
export class Forbidden extends ApiError {
	/** The permissions the route needs; none where the refusal is of the
	 * token's workspaces. */
	required: Permission[];
	/** Those of them the token lacks; none where it holds them all and
	 * the request reaches past the workspaces it sees. */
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
 * @returns A `Forbidden` for the hub's own 403 (its sentence, with the
 *   missing permissions when there are any), an `ApiError` with the hub's
 *   reason otherwise.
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
	return new ApiError((typeof said === 'string' && said) || text || fallback, status, body);
}
