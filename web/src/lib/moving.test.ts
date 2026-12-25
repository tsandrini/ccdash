import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { MoveStep } from './api/types.ts';
import { movingNote } from './moving.ts';

const to = (host: string, step: MoveStep) => ({
	host: 'navi',
	moving: { to: host, step, since: 1 }
});

test('a session on its way says where to and how far it is', () => {
	assert.equal(movingNote({ host: 'navi', moving: null }), null);
	assert.equal(movingNote(to('flat', 'stopping')), 'Moving to flat: stopping it on navi');
	assert.equal(movingNote(to('flat', 'syncing')), 'Moving to flat: its files are on their way');
	assert.equal(movingNote(to('flat', 'starting')), 'Moving to flat: starting it there');
	assert.equal(movingNote(to('navi', 'stopping')), 'Restarting: stopping it');
	assert.equal(movingNote(to('navi', 'starting')), 'Restarting: starting it again');
});
