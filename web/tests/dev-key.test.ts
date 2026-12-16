// Which requests the dev server signs with its key (`just panel-live`):
// this machine's own, made to the dev server itself, and no other.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isLoopback, signs } from '../src/lib/dev-key.ts';

const local = (headers: Record<string, string> = {}, remoteAddress = '127.0.0.1') =>
	signs({ remoteAddress, headers: { host: 'localhost:5173', ...headers } });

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
	assert.ok(local({ host: '127.0.0.1:5173' }));
	assert.ok(local({ host: '[::1]:5173' }));
	assert.ok(local({ host: 'panel.localhost:5173' }));
	// the panel's own fetches, and an address typed into the bar
	assert.ok(local({ 'sec-fetch-site': 'same-origin', origin: 'http://localhost:5173' }));
	assert.ok(local({ 'sec-fetch-site': 'none' }));
});

test('a request from another address gets nothing added', () => {
	assert.ok(!local({ host: '192.168.1.5:5173' }, '192.168.1.20'));
	assert.ok(!local({}, '192.168.1.20'));
	assert.ok(!local({}, '::ffff:10.0.0.7'));
	assert.ok(!signs({ headers: { host: 'localhost:5173' } }));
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
	assert.ok(!local({ host: 'evil.example:5173' }));
	assert.ok(!local({ host: 'localhost.evil.example:5173' }));
	assert.ok(!signs({ remoteAddress: '127.0.0.1', headers: {} }));
});
