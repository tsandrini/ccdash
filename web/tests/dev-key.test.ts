// Which requests the dev server signs with its key (`just panel-live`):
// this machine's own, made to the dev server itself, and no other; and
// that the requests that would end that key (Sign out, a Revoke of its
// own row) are never among them.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { endsOwnToken, isLoopback, revokedId, signs, verdict } from '../src/lib/dev-key.ts';

const local = (headers: Record<string, string> = {}, remoteAddress = '127.0.0.1') =>
	signs({ remoteAddress, headers: { host: 'localhost:5180', ...headers } });

test('loopback is 127.0.0.0/8 and ::1, mapped or not', () => {
	for (const address of ['127.0.0.1', '127.8.9.10', '::1', '::ffff:127.0.0.1'])
		assert.ok(isLoopback(address), address);
	for (const address of [
		'192.168.1.20',
		'10.0.0.1',
		'::ffff:192.168.1.20',
		'fe80::1',
		'',
		undefined
	])
		assert.ok(!isLoopback(address), String(address));
});

test("this machine's own requests are signed", () => {
	assert.ok(local());
	assert.ok(local({}, '::1'));
	assert.ok(local({ host: '127.0.0.1:5180' }));
	assert.ok(local({ host: '[::1]:5180' }));
	assert.ok(local({ host: 'panel.localhost:5180' }));
	// the panel's own fetches, and an address typed into the bar
	assert.ok(local({ 'sec-fetch-site': 'same-origin', origin: 'http://localhost:5180' }));
	assert.ok(local({ 'sec-fetch-site': 'none' }));
});

test('a request from another address gets nothing added', () => {
	assert.ok(!local({ host: '192.168.1.5:5180' }, '192.168.1.20'));
	assert.ok(!local({}, '192.168.1.20'));
	assert.ok(!local({}, '::ffff:10.0.0.7'));
	assert.ok(!signs({ headers: { host: 'localhost:5180' } }));
});

test('what a proxy on this machine passes on is not this machine', () => {
	assert.ok(!local({ 'x-forwarded-for': '203.0.113.9' }));
	assert.ok(!local({ forwarded: 'for=203.0.113.9' }));
	assert.ok(!local({ 'x-real-ip': '203.0.113.9' }));
});

test('another site cannot act with the key through this browser', () => {
	// a page elsewhere posting to the dev server
	assert.ok(!local({ 'sec-fetch-site': 'cross-site', origin: 'https://evil.example' }));
	assert.ok(!local({ origin: 'https://evil.example' }));
	assert.ok(!local({ 'sec-fetch-site': 'same-site' }));
	// another dev server on this machine is another origin
	assert.ok(!local({ origin: 'http://localhost:3000' }));
	// a foreign name that resolves to loopback
	assert.ok(!local({ host: 'evil.example:5180' }));
	assert.ok(!local({ host: 'localhost.evil.example:5180' }));
	assert.ok(!signs({ remoteAddress: '127.0.0.1', headers: {} }));
});

/** What becomes of a request this machine made to the dev server, whose
 * key is the token `id` on the hub. */
const own = (
	method: string,
	url: string,
	headers: Record<string, string> = {},
	id?: number | null
) =>
	verdict(
		{
			remoteAddress: '127.0.0.1',
			headers: { host: 'localhost:5180', ...headers },
			method,
			url
		},
		id
	);

test('the dev server answers the request that would end its key, and never signs it', () => {
	assert.equal(own('DELETE', '/api/v1/me'), 'refuse');
	// the panel's own fetch
	assert.equal(
		own('DELETE', '/api/v1/me', {
			'sec-fetch-site': 'same-origin',
			origin: 'http://localhost:5180'
		}),
		'refuse'
	);
	// the same route as a proxy in front of the hub may read it
	for (const url of [
		'/api/v1/me?x=1',
		'/api/v1/me/',
		'/api/v1//me',
		'//api/v1/me',
		'/api/v1/./me',
		'/api/v1/tokens/../me',
		'/api/v1/%6De',
		'/api/v1/me%2F',
		'/api%2Fv1%2Fme'
	])
		assert.equal(own('DELETE', url), 'refuse', url);
});

test('the dev server answers a revoke of its own key by its row, and never signs it', () => {
	assert.equal(own('DELETE', '/api/v1/tokens/7', {}, 7), 'refuse');
	// the panel's own fetch
	assert.equal(
		own(
			'DELETE',
			'/api/v1/tokens/7',
			{ 'sec-fetch-site': 'same-origin', origin: 'http://localhost:5180' },
			7
		),
		'refuse'
	);
	// the same route and the same number as the hub may read them
	for (const url of [
		'/api/v1/tokens/7?x=1',
		'/api/v1/tokens/7/',
		'/api/v1//tokens/7',
		'/api/v1/tokens/./7',
		'/api/v1/tokens/8/../7',
		'/api/v1/tokens/%37',
		'/api/v1/tokens/07',
		'/api/v1/tokens/+7',
		'/api/v1/tokens/%2B007',
		'/api%2Fv1%2Ftokens%2F7'
	])
		assert.equal(own('DELETE', url, {}, 7), 'refuse', url);
	assert.equal(own('delete', '/api/v1/tokens/7', {}, 7), 'refuse');
	// Sign out is refused whatever the key's row is, known or not
	assert.equal(own('DELETE', '/api/v1/me', {}, 7), 'refuse');
	assert.equal(own('DELETE', '/api/v1/me', {}, null), 'refuse');
});

test('another token is revoked, and the own one changed, with the key', () => {
	for (const url of [
		'/api/v1/tokens/3',
		'/api/v1/tokens/70',
		'/api/v1/tokens/17',
		'/api/v1/tokens/-7',
		'/api/v1/tokens/7x',
		'/api/v1/tokens/7.0',
		'/api/v1/tokens/7/renew',
		'/api/v1/tokens'
	])
		assert.equal(own('DELETE', url, {}, 7), 'sign', url);
	// lowering its own grant, renewing and renaming itself are the key's to do
	assert.equal(own('PATCH', '/api/v1/tokens/7', {}, 7), 'sign');
	assert.equal(own('POST', '/api/v1/tokens/7/renew', {}, 7), 'sign');
	assert.equal(own('GET', '/api/v1/tokens/7', {}, 7), 'sign');
	// a token without a row (the hub's configured one) has none to keep
	assert.equal(own('DELETE', '/api/v1/tokens/7', {}, null), 'sign');
	assert.equal(own('DELETE', '/api/v1/tokens/0', {}, null), 'sign');
});

test('a revoke names its token as the hub reads the id', () => {
	const id = (url: string, method = 'DELETE') => revokedId({ method, url });
	assert.equal(id('/api/v1/tokens/7'), '7');
	assert.equal(id('/api/v1/tokens/%2B007?x=1'), '7');
	assert.equal(id('/api/v1/tokens/000'), '0');
	assert.equal(id('/api/v1/tokens/12345678901234567890'), '12345678901234567890');
	for (const url of [
		'/api/v1/tokens',
		'/api/v1/tokens/',
		'/api/v1/tokens/-7',
		'/api/v1/tokens/seven',
		'/api/v1/tokens/7/renew',
		'/api/v1/me'
	])
		assert.equal(id(url), null, url);
	assert.equal(id('/api/v1/tokens/7', 'PATCH'), null);
	assert.equal(revokedId({ url: '/api/v1/tokens/7' }), null);
});

test('everything else this machine asks is signed', () => {
	assert.equal(own('GET', '/api/v1/me'), 'sign');
	assert.equal(own('GET', '/api/v1/snapshot'), 'sign');
	assert.equal(own('DELETE', '/api/v1/tokens/3'), 'sign');
	assert.equal(own('DELETE', '/api/v1/me/x'), 'sign');
	assert.equal(own('DELETE', '/api/v1/meow'), 'sign');
	assert.equal(own('POST', '/api/v1/me'), 'sign');
	assert.equal(own('DELETE', '/api/v1/%zz'), 'sign');
});

test('a request with a token of its own goes on untouched, whatever it asks', () => {
	const other = (headers: Record<string, string>, remoteAddress: string, url = '/api/v1/me') =>
		verdict({ remoteAddress, headers, method: 'DELETE', url }, 7);
	// another device signing itself out through the dev server
	assert.equal(other({ host: '192.168.1.5:5180' }, '192.168.1.20'), 'pass');
	assert.equal(
		other({ host: 'localhost:5180', 'x-forwarded-for': '203.0.113.9' }, '127.0.0.1'),
		'pass'
	);
	// another site's page gets neither the key nor an answer in its name
	assert.equal(
		other({ host: 'localhost:5180', origin: 'https://evil.example' }, '127.0.0.1'),
		'pass'
	);
	// another device revoking the row that happens to be the dev server's key: the hub's to judge
	assert.equal(other({ host: '192.168.1.5:5180' }, '192.168.1.20', '/api/v1/tokens/7'), 'pass');
});

test('ending the own token is DELETE on /api/v1/me alone', () => {
	assert.ok(endsOwnToken({ method: 'DELETE', url: '/api/v1/me' }));
	assert.ok(endsOwnToken({ method: 'delete', url: '/api/v1/me' }));
	assert.ok(!endsOwnToken({ method: 'DELETE', url: '/api/v1/tokens' }));
	assert.ok(!endsOwnToken({ method: 'PATCH', url: '/api/v1/me' }));
	assert.ok(!endsOwnToken({ url: '/api/v1/me' }));
	assert.ok(!endsOwnToken({ method: 'DELETE' }));
});

test('ending the own token is also DELETE on its own row, once its id is known', () => {
	assert.ok(endsOwnToken({ method: 'DELETE', url: '/api/v1/tokens/7' }, 7));
	assert.ok(!endsOwnToken({ method: 'DELETE', url: '/api/v1/tokens/7' }, 8));
	assert.ok(!endsOwnToken({ method: 'DELETE', url: '/api/v1/tokens/7' }, null));
	assert.ok(!endsOwnToken({ method: 'DELETE', url: '/api/v1/tokens/7' }));
	assert.ok(!endsOwnToken({ method: 'PATCH', url: '/api/v1/tokens/7' }, 7));
});
