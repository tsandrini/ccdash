import assert from 'node:assert/strict';
import { test } from 'node:test';
import { blankIn, inBash, needsBash, setsUp } from '../src/lib/shell-fit.ts';

test('what fish refuses goes through bash', () => {
	for (const command of [
		'(cd api && make)',
		'for f in *; do echo $f; done',
		'if [ -e a ]; then\n  rm a\nfi',
		"cat <<'EOF' > a\nx\nEOF",
		'diff <(ls a) <(ls b)',
		'[[ -n $A ]] && echo yes',
		'A=1; echo $A',
		'echo "$((1 + 2))"',
		'echo "`date`"',
		"printf $'a\\tb'"
	])
		assert.ok(needsBash(command), command);
});

test('what fish reads as bash does is left alone', () => {
	for (const command of [
		'git -C ~/code/app commit -m "fix: the limit (of a page)"',
		'A=1 make test',
		'cd api && make',
		'echo "$HOME" "$(date)"',
		"ssh web 'for f in *; do echo $f; done'",
		'grep "<<EOF" a.sh'
	])
		assert.ok(!needsBash(command), command);
});

test('a command that only sets something is told from one that runs with it', () => {
	assert.ok(setsUp('TOKEN=$(cat token)'));
	assert.ok(setsUp('A=1 B="two words"'));
	assert.ok(!setsUp('A=1 make test'));
	assert.ok(!setsUp('make'));
});

test('a command for bash keeps its quotes in fish', () => {
	assert.equal(inBash(`echo 'a' \\n`), String.raw`bash -c 'echo \'a\' \\n'`);
});

test('a place to fill in is found, a redirection is none', () => {
	assert.equal(blankIn('ssh <host> uptime'), '<host>');
	assert.equal(blankIn('scp a.txt me@<host>:/tmp'), '<host>');
	assert.equal(blankIn('git push origin <branch name>'), '<branch name>');
	assert.equal(blankIn('git -C ~/a commit -m "<subject>"'), '<subject>');
	assert.equal(blankIn('sort <in >out'), null);
	assert.equal(blankIn("echo '<host>'"), null);
});
