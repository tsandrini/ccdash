// The cutter of command blocks and the test that takes a block without a
// language for commands. Run with `npm test` (Node's own runner: the
// helpers under test import nothing).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { commandsOf, readsAsCommands, runnable, whatRan } from '../src/lib/commands.ts';

test('a block is cut into its commands', () => {
	assert.deepEqual(commandsOf('git add -A\n# then\ngit commit \\\n  -m "x"'), [
		'git add -A',
		'git commit -m "x"'
	]);
	assert.deepEqual(commandsOf('for f in *; do\n  echo $f\ndone\nls'), [
		'for f in *; do\n  echo $f\ndone',
		'ls'
	]);
	assert.deepEqual(commandsOf('$ ls\na  b\n$ pwd\n/home'), ['ls', 'pwd']);
	assert.deepEqual(commandsOf('cat <<EOF > x\nline\nEOF\nls'), ['cat <<EOF > x\nline\nEOF', 'ls']);
	// Claude Code's "type this at my prompt"
	assert.deepEqual(commandsOf('! gcloud auth login'), ['gcloud auth login']);
});

test('the languages of commands', () => {
	for (const lang of ['sh', 'bash', 'Shell', 'zsh', 'fish', 'console', 'shell-session']) {
		assert.ok(runnable(lang), lang);
	}
	for (const lang of [null, undefined, '', 'nix', 'diff', 'text', 'rust']) {
		assert.ok(!runnable(lang), String(lang));
	}
});

test('a block without a language is commands when every line reads as one', () => {
	const yes = [
		'git -C ~/app/.claude/worktrees/fix add -A\ngit -C ~/app/.claude/worktrees/fix commit -m "fix: it"\ngit -C ~/app merge --ff-only fix',
		'cd ~/code/tools && direnv allow\nprovision-test plan -p ct-148',
		// an unknown program beside known ones
		'git -C ~/tensorfiles apply -p1 ~/tmp/x.patch\nnh os switch',
		'sudo modprobe -r it87\nsudo modprobe hwmon-vid',
		'NIX_SSHOPTS="-p 2222 -C" nixos-rebuild switch --flake .#host',
		'~/code/meta/scripts/recreate-test rehearse 249 192.168.11.249/24',
		'./deploy.sh install.yaml -e source=github',
		'pi-roll',
		'radar_cli rpc cmd odrive velocity -- 0.5\nmkdir -p /mnt/data/run_02',
		'until [ -e ~/.config/x.json ]; do sleep 1; done; nix run ~/code/x',
		'# on the server\nssh root@192.168.11.202\nrunuser -u app -- python3 -c \'import sqlite3; c = sqlite3.connect("/var/lib/app/state.db"); c.commit()\'',
		'ifmetric enp3s0 100 && ifmetric enp1s0 200 && ip route del 8.8.8.8 dev enp1s0; ip route del 8.8.4.4 dev enp1s0',
		'provision apply -p ct-148 --set a=1 --set b=2 --set c=3 --set d=4 --set e=5 --set f=6 --set g=7 --set h=8',
		'$ ls -la\ntotal 0\n$ git status',
		'! gh auth login'
	];
	for (const block of yes) assert.ok(readsAsCommands(block), block);

	const no = [
		'',
		'Read the plan document and build stage 0, then stage 1.',
		'error: linker `cc` not found\n  |\n  = note: No such file or directory',
		"src/core/config.cpp:839: multiple definition of `config()'",
		'c3eda1e5ee99d252b9de78d08398168773ea004d1bf40d5ff6a7477caf6e42ba',
		'location ~ ^/(doku|feed)\\.php$ {\n    fastcgi_pass unix:/run/php.sock;\n}',
		'listen 80;\nserver_name example.org;',
		'backend be_app\n    server app1 10.0.0.1:3000 check',
		'dhcp-range=set:srv,192.168.11.0,static,255.255.255.0,12h',
		'# /etc/ssh/sshd_config\nPasswordAuthentication no\nPermitRootLogin no',
		'Subject: no connection since Sunday\n\nHello,\nthe radar is down.',
		'phone ──Wi-Fi──► modem 192.168.200.10',
		'ruff (api, tools)....Failed\n- hook id: ruff',
		'running 3 tests\ntest a ... ok',
		'let x = compute();\nreturn x;',
		// one command alone that nothing marks as one
		'niri msg output DP-1 scale 2',
		'fix the login redirect',
		'x'.repeat(9000)
	];
	for (const block of no) assert.ok(!readsAsCommands(block), block.slice(0, 60));
});

const gone = (text: string, more: object = {}) => ({
	text,
	ran: null,
	state: 'done',
	code: 0 as number | null,
	...more
});

test('only an exit code of 0 is a success', () => {
	assert.equal(whatRan([gone('a'), gone('b')]), 'I ran all of your commands and they went well.');
	const unseen = whatRan([gone('a', { code: null })]);
	assert.ok(!unseen.includes('went well'));
	assert.match(unseen, /does not tell how they ended/);
	assert.match(whatRan([gone('a'), gone('b', { code: null })]), /not known:\n- `b`$/);
});

test('what did not go as it was left is told by command', () => {
	const said = whatRan([
		gone('a'),
		gone('b', { state: 'skipped', code: null }),
		gone('c', { state: 'failed', code: 2 }),
		gone('d', { ran: 'd --fast' }),
		gone('e', { state: 'waiting', code: null })
	]);
	assert.equal(
		said,
		'I ran your commands, except:\n- skipped: `b`\n- failed (exit 2): `c`\n- changed: `d --fast`\n- not run: `e`'
	);
});
