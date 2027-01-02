// The words `just rig shot` takes before a picture (`--do`, the scene
// files): what each line is read as, what is refused and how the refusal
// names the line; and that every scene file kept in `web/scenes` reads.
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import {
	grantOf,
	grantWord,
	isHeld,
	isRow,
	parseDo,
	parseLine,
	parseScenes,
	pickScenes,
	Refused,
	shotFile,
	slug,
	unsecret,
	VIEWPORTS,
	wordsOf
} from '../scripts/scenes.ts';

const SCENES = join(import.meta.dirname, '../scenes');

/** What a line is refused with. */
const refusal = (line: string) => {
	try {
		parseLine(line);
	} catch (e) {
		assert.ok(e instanceof Refused, `${line}: ${String(e)}`);
		return e.message;
	}
	return assert.fail(`'${line}' was taken`);
};

test('a step is its word and a selector as Playwright reads it', () => {
	assert.deepEqual(parseLine('click data-testid=key-new'), {
		kind: 'click',
		target: 'data-testid=key-new',
		line: 'click data-testid=key-new'
	});
	assert.deepEqual(parseLine('  hover role=button[name="New key"]  '), {
		kind: 'hover',
		target: 'role=button[name="New key"]',
		line: 'hover role=button[name="New key"]'
	});
	for (const kind of ['menu', 'wait', 'gone'])
		assert.deepEqual(parseLine(`${kind} role=dialog >> text=Done`), {
			kind,
			target: 'role=dialog >> text=Done',
			line: `${kind} role=dialog >> text=Done`
		});
	assert.deepEqual(parseLine('press Control+K'), {
		kind: 'press',
		key: 'Control+K',
		line: 'press Control+K'
	});
	assert.deepEqual(parseLine('shot open-2'), { kind: 'shot', name: 'open-2', line: 'shot open-2' });
	assert.deepEqual(parseLine('pause'), { kind: 'pause', line: 'pause' });
	assert.deepEqual(parseLine('back'), { kind: 'back', line: 'back' });
	assert.deepEqual(parseLine('swipe role=dialog >> img left'), {
		kind: 'swipe',
		target: 'role=dialog >> img',
		to: 'left',
		line: 'swipe role=dialog >> img left'
	});
	assert.deepEqual(parseLine('swipe data-testid=stage right'), {
		kind: 'swipe',
		target: 'data-testid=stage',
		to: 'right',
		line: 'swipe data-testid=stage right'
	});
	assert.deepEqual(parseLine('pinch data-testid=stage out'), {
		kind: 'pinch',
		target: 'data-testid=stage',
		to: 'out',
		line: 'pinch data-testid=stage out'
	});
});

test('fill ends in its text, see may: in double quotes, as JSON writes them', () => {
	const fill = parseLine('fill data-testid=token-label "CI \\"nightly\\" script"');
	assert.deepEqual(fill, {
		kind: 'fill',
		target: 'data-testid=token-label',
		text: 'CI "nightly" script',
		line: 'fill data-testid=token-label "CI \\"nightly\\" script"'
	});
	assert.deepEqual(parseLine('fill [aria-label="Search"] ""'), {
		kind: 'fill',
		target: '[aria-label="Search"]',
		text: '',
		line: 'fill [aria-label="Search"] ""'
	});

	const see = parseLine('see data-testid=grant-count "9 of 28 picked"');
	assert.equal(see.kind === 'see' && see.target, 'data-testid=grant-count');
	assert.equal(see.kind === 'see' && see.text, '9 of 28 picked');

	const bare = parseLine('see data-testid=grant-field >> input[value="own"]:checked');
	assert.equal(
		bare.kind === 'see' && bare.target,
		'data-testid=grant-field >> input[value="own"]:checked'
	);
	assert.equal(bare.kind === 'see' && bare.text, undefined);

	// NOTE: a text is what follows a space; a quote that closes an attribute is the selector's
	const attr = parseLine('see [data-code="sessions:stop"]');
	assert.equal(attr.kind === 'see' && attr.target, '[data-code="sessions:stop"]');
	assert.equal(attr.kind === 'see' && attr.text, undefined);
});

test('a line that is no step says what it should have been', () => {
	assert.match(
		refusal('tap data-testid=key-new'),
		/'tap' is no step \(click, menu, fill, .*\) and no row/
	);
	assert.match(refusal(''), /'' is no step/);
	assert.match(refusal('click'), /click takes a selector/);
	assert.match(refusal('gone'), /gone takes a selector/);
	assert.match(refusal('see'), /see takes a selector/);
	assert.match(refusal('press'), /press takes one key/);
	assert.match(refusal('press Control K'), /press takes one key/);
	assert.match(refusal('pause 3'), /pause takes nothing/);
	assert.match(refusal('back 2'), /back takes nothing/);
	assert.match(refusal('swipe data-testid=stage'), /swipe takes a selector and where/);
	assert.match(refusal('swipe left'), /swipe takes a selector and where/);
	assert.match(refusal('swipe data-testid=stage up'), /swipe takes a selector and where/);
	assert.match(refusal('pinch data-testid=stage'), /pinch takes a selector and where/);
	assert.match(refusal('pinch data-testid=stage left'), /pinch takes a selector and where/);
	assert.match(refusal('shot New Key'), /shot takes a name .* not 'New Key'/);
	assert.match(refusal('shot ../../etc'), /shot takes a name/);
	assert.match(refusal('fill data-testid=token-label'), /fill takes a selector and the text/);
	assert.match(refusal('fill data-testid=token-label CI'), /fill takes a selector and the text/);
	assert.match(refusal('fill data-testid=token-label "a\\q"'), /is no text/);
});

test('a row is a key or a link, with what it is granted and how long it lives', () => {
	const key = parseLine('key "Old script" read-only ended 2d');
	assert.ok(isRow(key));
	assert.deepEqual(key, {
		kind: 'key',
		label: 'Old script',
		grant: { preset: 'read-only' },
		ended: 2,
		line: 'key "Old script" read-only ended 2d'
	});
	assert.deepEqual(parseLine('key ci devices:read,sessions:read 30d'), {
		kind: 'key',
		label: 'ci',
		grant: { codes: ['devices:read', 'sessions:read'] },
		days: 30,
		line: 'key ci devices:read,sessions:read 30d'
	});
	assert.deepEqual(parseLine('link "Tablet" owner'), {
		kind: 'link',
		label: 'Tablet',
		grant: { preset: 'owner' },
		line: 'link "Tablet" owner'
	});
	assert.ok(!isRow(parseLine('click text=key')));

	assert.deepEqual(grantOf('owner'), { preset: 'owner' });
	assert.deepEqual(grantOf('devices:read'), { codes: ['devices:read'] });
});

test('a grant is held to workspaces after an @', () => {
	assert.deepEqual(grantOf('observer@acme'), { preset: 'observer', workspaces: ['acme'] });
	assert.deepEqual(grantOf('devices:manage,devices:read@acme,personal'), {
		codes: ['devices:manage', 'devices:read'],
		workspaces: ['acme', 'personal']
	});
	// NOTE: without an @ the body names no workspaces: the token sees what its maker sees
	assert.ok(!('workspaces' in grantOf('owner')));
	assert.deepEqual([isHeld('owner@acme'), isHeld('owner')], [true, false]);
	assert.deepEqual([grantWord('owner@acme'), grantWord('read-only')], ['owner', 'read-only']);
	assert.deepEqual(parseLine('key "Tablet" observer@acme 30d'), {
		kind: 'key',
		label: 'Tablet',
		grant: { preset: 'observer', workspaces: ['acme'] },
		days: 30,
		line: 'key "Tablet" observer@acme 30d'
	});
	assert.deepEqual(parseLine('link "Work phone" owner@acme,personal'), {
		kind: 'link',
		label: 'Work phone',
		grant: { preset: 'owner', workspaces: ['acme', 'personal'] },
		line: 'link "Work phone" owner@acme,personal'
	});
	for (const wrong of ['owner@', '@acme', 'owner@acme@personal', 'owner@acme,,personal', 'owner@,'])
		assert.throws(() => grantOf(wrong), Refused, wrong);
	assert.match(refusal('key ci owner@ 3d'), /'owner@' is no grant: .* \(owner@acme\)/);
	// a scene's own key, and the file's
	const file = parseScenes(
		'as owner@acme\nscene a /a\n\tshot open\nscene b /b\n\tas observer@personal\n\tshot open',
		'x.scenes'
	);
	assert.deepEqual(
		file.scenes.map((scene) => scene.as),
		['owner@acme', 'observer@personal']
	);
	assert.throws(() => parseScenes('as owner@\nscene a /a\n\tshot open', 'x.scenes'), {
		message: /^x\.scenes:1: 'owner@' is no grant/
	});
});

test('a row the hub would not keep is refused before anything starts', () => {
	assert.match(
		refusal('key'),
		/a row is `key LABEL PRESET\|CODES\[@WORKSPACES\] \[<N>d \| ended <N>d\]`/
	);
	assert.match(refusal('key "Old script"'), /a row is `key LABEL/);
	assert.match(refusal('link "Tablet" owner 3d'), /a link lives an hour/);
	assert.match(refusal('key ci read-only 0d'), /a key's life is a number of days from 1 to 3650/);
	assert.match(refusal('key ci read-only 3651d'), /from 1 to 3650/);
	assert.match(refusal('key ci read-only soon'), /not 'soon'/);
	// NOTE: the hub drops an ended key after a week, so a row that old would not be there
	assert.match(refusal('key ci read-only ended 7d'), /from 1 to 6/);
	assert.match(refusal('key ci read-only ended'), /how long ago a key ended .* not ''/);
	assert.match(refusal('key ci read-only ended 2d more'), /a row is `key LABEL/);
});

test('--do: rows first, then steps; a wrong line is named', () => {
	const said = parseDo(['key "Old script" read-only 3d', 'click data-testid=key-new', 'shot open']);
	assert.deepEqual(
		said.rows.map((row) => row.label),
		['Old script']
	);
	assert.deepEqual(
		said.steps.map((step) => step.kind),
		['click', 'shot']
	);
	assert.deepEqual(parseDo([]), { rows: [], steps: [] });

	assert.throws(() => parseDo(['click text=New', 'key ci owner']), {
		name: 'Error',
		message:
			"--do 'key ci owner': a row is made before the page opens: it goes before the first step"
	});
	assert.throws(
		() => parseDo(['clck text=New']),
		(e) => {
			assert.ok(e instanceof Refused);
			assert.match(e.message, /^--do 'clck text=New': 'clck' is no step/);
			return true;
		}
	);
});

const FILE = `# Settings › Devices: the dialogs
as owner
viewports phone, laptop

# New key
scene new-key /settings/devices
	click data-testid=key-new
	shot open

scene limited /settings/devices
	as devices:read,sessions:read
	key "Deploy script" owner
	see data-testid=grant-closed "holds 2 of the"
`;

test('a scene file: what it is about, whom its scenes are, their rows and steps', () => {
	const file = parseScenes(FILE, 'devices.scenes');
	assert.equal(file.about, 'Settings › Devices: the dialogs');
	assert.deepEqual(file.viewports, ['phone', 'laptop']);
	assert.deepEqual(
		file.scenes.map((scene) => [scene.name, scene.route, scene.as]),
		[
			['new-key', '/settings/devices', 'owner'],
			['limited', '/settings/devices', 'devices:read,sessions:read']
		]
	);
	assert.deepEqual(
		file.scenes[0].steps.map((step) => step.line),
		['click data-testid=key-new', 'shot open']
	);
	assert.deepEqual(file.scenes[0].rows, []);
	assert.equal(file.scenes[1].rows[0].label, 'Deploy script');
	assert.equal(file.scenes[1].steps.length, 1);

	const plain = parseScenes('scene now /\n', 'now.scenes');
	assert.equal(plain.about, '');
	assert.equal(plain.viewports, undefined);
	assert.deepEqual(plain.scenes, [{ name: 'now', route: '/', rows: [], steps: [] }]);
});

test('a scene file that is wrong is refused with its file and line', () => {
	const refused = (text: string) => {
		try {
			parseScenes(text, 'x.scenes');
		} catch (e) {
			assert.ok(e instanceof Refused, String(e));
			return e.message;
		}
		return assert.fail('the file was taken');
	};
	assert.match(refused('click text=New'), /^x\.scenes:1: 'click' before the first scene/);
	assert.match(refused('# x\nscene New /a'), /^x\.scenes:2: a scene is `scene NAME ROUTE`/);
	assert.match(refused('scene a settings'), /^x\.scenes:1: a scene is/);
	assert.match(refused('scene a /a extra'), /^x\.scenes:1: a scene is/);
	assert.match(refused('scene a /a\nscene a /b'), /^x\.scenes:2: there are two scenes 'a'/);
	assert.match(refused('scene a /a\n\tclck text=New'), /^x\.scenes:2: 'clck' is no step/);
	assert.match(
		refused('scene a /a\n\tclick text=New\n\n\tkey ci owner'),
		/^x\.scenes:4: a row is made before the page opens/
	);
	assert.match(refused('scene a /a\n\tclick text=New\n\tas owner'), /^x\.scenes:3: a scene's `as`/);
	assert.match(refused('as owner read-only'), /^x\.scenes:1: as takes a preset/);
	assert.match(
		refused('viewports phone,watch'),
		/^x\.scenes:1: viewports takes phone-small, .* not/
	);
	assert.match(refused('viewports'), /^x\.scenes:1: viewports takes/);
	assert.match(
		refused('scene a /a\nviewports phone'),
		/^x\.scenes:2: `viewports` is for the whole/
	);
});

test('a name on the command line is a file, or one scene of it', () => {
	const files = new Map([
		['devices', parseScenes(FILE, 'devices.scenes')],
		['now', parseScenes('scene now /\n', 'now.scenes')]
	]);
	const all = pickScenes(files, 'devices');
	assert.deepEqual(
		all.map((scene) => `${scene.file}/${scene.name}`),
		['devices/new-key', 'devices/limited']
	);
	assert.deepEqual(all[0].viewports, ['phone', 'laptop']);

	const one = pickScenes(files, 'devices/limited');
	assert.equal(one.length, 1);
	assert.equal(one[0].as, 'devices:read,sessions:read');
	assert.equal(pickScenes(files, 'now')[0].viewports, undefined);

	assert.throws(() => pickScenes(files, 'nope'), {
		message: "No scenes 'nope': there are devices, now."
	});
	assert.throws(() => pickScenes(files, 'devices/nope'), {
		message: "No scene 'nope' in devices: it has new-key, limited."
	});
	assert.throws(() => pickScenes(files, 'devices/new-key/open'), /No scenes 'devices'/);
	assert.throws(() => pickScenes(new Map(), 'devices'), /there are none/);
});

test("a picture's file: the viewport, the page or scene, its place in the sequence", () => {
	assert.equal(slug('/'), 'now');
	assert.equal(slug('/settings/devices'), 'settings-devices');
	assert.equal(slug('/sessions/past?q=x'), 'sessions-past-q-x');
	assert.equal(shotFile('phone', 'settings-devices', null, ''), 'phone-settings-devices.png');
	assert.equal(
		shotFile('phone', 'settings-devices', null, '-as-read-only'),
		'phone-settings-devices-as-read-only.png'
	);
	assert.equal(
		shotFile('laptop', 'devices-new-key', { n: 2, name: 'ticked' }, ''),
		'laptop-devices-new-key-2-ticked.png'
	);
	assert.equal(
		shotFile('laptop', 'devices-new-key', { n: 3, name: 'failed' }, '-as-owner'),
		'laptop-devices-new-key-3-failed-as-owner.png'
	);
});

test('a text is found by its letters, whatever white space the page has', () => {
	assert.ok(wordsOf('2 found').test('2\n\t found'));
	assert.ok(wordsOf('  2   found ').test('shell: 2 found'));
	assert.ok(!wordsOf('Read-only').test('read-only'));
	assert.ok(wordsOf('+1').test('Not saved yet: +1 −1'));
	assert.ok(!wordsOf('a.c').test('abc'));
	assert.ok(wordsOf('(it only reads)').test('a key (it only reads)'));
});

test('a line the sweep prints leaves out what a page shows one time', () => {
	const key = ['ccd', 'Ab12', 'x9-Yz_0'].join('_');
	assert.equal(unsecret(`it is there, but says "${key}"`), 'it is there, but says "ccd_…"');
	assert.equal(
		unsecret(`<div> of token-new "${key.slice(0, 9)}" is cut off`),
		'<div> of token-new "ccd_…" is cut off'
	);
	assert.equal(
		unsecret('says "http://127.0.0.1:7850/#token=Ab12-x9_Yz" twice: /?token=q1&x=1'),
		'says "http://127.0.0.1:7850/#token=…" twice: /?token=…&x=1'
	);
	const plain = 'the dialog "New key" is 124px wider than the screen';
	assert.equal(unsecret(plain), plain);
	assert.equal(unsecret('missing tokens:manage'), 'missing tokens:manage');
});

test('the standard viewports are the eight the docs name', () => {
	assert.deepEqual(Object.keys(VIEWPORTS), [
		'phone-small',
		'phone',
		'phone-landscape',
		'tablet',
		'upright',
		'laptop-small',
		'laptop',
		'desktop-4k'
	]);
});

test('every scene file kept in web/scenes reads, and says what it is about', () => {
	const names = readdirSync(SCENES).filter((name) => name.endsWith('.scenes'));
	assert.ok(names.includes('devices.scenes'), names.join(', '));
	for (const name of names) {
		assert.match(name, /^[a-z0-9][a-z0-9-]*\.scenes$/, name);
		const file = parseScenes(readFileSync(join(SCENES, name), 'utf8'), name);
		assert.ok(file.about, `${name}: its first line is a comment saying what it is about`);
		assert.ok(file.scenes.length, `${name}: no scene`);
		for (const scene of file.scenes) {
			assert.ok(scene.steps.length, `${name}/${scene.name}: no step`);
			// NOTE: two pictures of one name are told apart by their number only
			const shots = scene.steps.flatMap((step) => (step.kind === 'shot' ? [step.name] : []));
			assert.equal(new Set(shots).size, shots.length, `${name}/${scene.name}: ${shots.join(', ')}`);
		}
	}
});
