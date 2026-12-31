// What the dialog that changes a session's project offers.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { LaunchTarget } from '../src/lib/api/types.ts';
import { ofDirectory, offers } from '../src/lib/project-move.ts';

const targets: LaunchTarget[] = [
	{
		host: 'navi',
		models: [],
		workspaces: [
			{ name: 'home', projects: ['web', 'api'], dir: '/home/me/home/' },
			{ name: 'work', projects: ['other'], dir: '/home/me/work' }
		]
	},
	{
		host: 'flat',
		models: [],
		workspaces: [{ name: 'home', projects: ['api', 'tools'], dir: null }]
	}
];

test('every project of the workspace is offered once, and says when the machine lacks it', () => {
	assert.deepEqual(offers(targets, 'home', 'navi'), [
		{ name: 'api', here: true },
		{ name: 'tools', here: false },
		{ name: 'web', here: true }
	]);
	assert.deepEqual(offers(targets, 'nowhere', 'navi'), []);
});

test('a directory is of the project it lies in, a worktree of its repository', () => {
	const of = (cwd: string, host = 'navi') => ofDirectory(targets, { host, workspace: 'home', cwd });
	assert.equal(of('/home/me/home/web/src'), 'web');
	assert.equal(of('/home/me/home/web/.claude/worktrees/fix'), 'web');
	assert.equal(of('/home/me/home'), null);
	assert.equal(of('/home/me/homely/web'), undefined);
	assert.equal(of('/home/me/home/api', 'flat'), undefined);
});
