// Where a browser stands by what it says of itself: the first answer to
// "This device is at my desk" when push is turned on.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { atDesk } from './notify.ts';

const ua = (userAgent: string, more: { mobile?: boolean; touchPoints?: number } = {}) =>
	atDesk({ userAgent, touchPoints: 0, ...more });

test('a browser on a computer stands at the desk', () => {
	assert.ok(ua('Mozilla/5.0 (X11; Linux x86_64; rv:146.0) Gecko/20100101 Firefox/146.0'));
	assert.ok(
		ua(
			'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36',
			{
				mobile: false
			}
		)
	);
	assert.ok(
		ua(
			'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15'
		)
	);
	// a laptop with a touch screen is still one
	assert.ok(
		ua(
			'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36',
			{
				mobile: false,
				touchPoints: 10
			}
		)
	);
});

test('a phone or a tablet does not', () => {
	assert.ok(
		!ua(
			'Mozilla/5.0 (Linux; Android 16; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Mobile Safari/537.36',
			{
				mobile: true,
				touchPoints: 5
			}
		)
	);
	// an Android tablet's Chrome says it is not mobile
	assert.ok(
		!ua(
			'Mozilla/5.0 (Linux; Android 16; Pixel Tablet) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36',
			{
				mobile: false,
				touchPoints: 5
			}
		)
	);
	assert.ok(!ua('Mozilla/5.0 (Android 16; Mobile; rv:146.0) Gecko/146.0 Firefox/146.0'));
	assert.ok(
		!ua(
			'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1',
			{
				touchPoints: 5
			}
		)
	);
	// iPadOS asks for the desktop site as a Mac, with a touch screen
	assert.ok(
		!ua(
			'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15',
			{
				touchPoints: 5
			}
		)
	);
	// whatever the address bar's "desktop site" makes of the rest
	assert.ok(
		!ua('Mozilla/5.0 (X11; Linux x86_64) Chrome/143.0.0.0 Safari/537.36', { mobile: true })
	);
});
