// What a refused request says in the panel: a 403 names the permission
// the token lacks, anything else gives the hub's reason.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ApiError, Forbidden, refusal } from '../src/lib/api/errors.ts';

test('a 403 is shown as what it is, naming the missing permission', () => {
	const error = refusal(
		403,
		JSON.stringify({
			message: 'this key may not do that: missing sessions:stop',
			required: ['sessions:stop'],
			missing: ['sessions:stop']
		}),
		'403 Forbidden'
	);
	assert.ok(error instanceof Forbidden && error instanceof ApiError);
	assert.equal(error.message, 'this key may not do that: missing sessions:stop');
	assert.deepEqual(
		[error.status, error.missing, error.required],
		[403, ['sessions:stop'], ['sessions:stop']]
	);
});

test("a 403 for what reaches past the token's workspaces names no permission", () => {
	const error = refusal(
		403,
		JSON.stringify({
			message: 'This key may not hand out every workspace: it sees only some workspaces',
			required: [],
			missing: []
		}),
		'403 Forbidden'
	);
	assert.ok(error instanceof Forbidden);
	// the hub's sentence is what is shown: nothing is put together from the codes
	assert.equal(
		error.message,
		'This key may not hand out every workspace: it sees only some workspaces'
	);
	assert.deepEqual([error.missing, error.required], [[], []]);
});

test("any other refusal gives the hub's reason, or what a proxy said", () => {
	const conflict = refusal(409, '{"error":"navi is not connected"}', '409 Conflict');
	assert.ok(!(conflict instanceof Forbidden));
	assert.deepEqual([conflict.message, conflict.status], ['navi is not connected', 409]);
	// a 403 that is not the hub's refusal stays a plain error
	assert.ok(!(refusal(403, '{"error":"no"}', '403 Forbidden') instanceof Forbidden));
	assert.equal(
		refusal(403, '<html>Forbidden</html>', '403 Forbidden').message,
		'<html>Forbidden</html>'
	);
	assert.equal(refusal(502, '', '502 Bad Gateway').message, '502 Bad Gateway');
	assert.equal(refusal(500, '{"error":""}', '500').message, '{"error":""}');
});
