import assert from 'node:assert/strict';
import { test } from 'node:test';
import { filesLabel, filesText, machinesText, sameFiles } from './machine-files.ts';

const on = (host: string, unit: string | null, why: string | null = null) => ({
	host,
	sync: { unit, why }
});
const off = (host: string) => ({ host, sync: null });

test('a form says how the files get to every machine', () => {
	assert.equal(filesText([off('desk')], 'project'), '', 'one machine: nothing to say');
	assert.match(
		filesText([off('desk'), off('lap')], 'project'),
		/^The workspace sync is off: every machine has files of its own.* sessions of the project/
	);
	const desk = on('desk', 'acme/shop');
	const lap = on('lap', 'acme/shop');
	const solo = on('solo', null, 'this machine does not sync its workspaces');
	assert.equal(
		filesText([desk, lap], 'project'),
		'The workspace sync keeps the files on desk and lap the same.'
	);
	assert.match(
		filesText([desk, lap, solo], 'workspace'),
		/on desk and lap the same\. solo has files of its own\. .*shared either way/
	);
	assert.match(filesText([desk, solo], 'project'), /does not carry it between these machines/);
	assert.equal(sameFiles(desk, lap), true);
	assert.equal(sameFiles(solo, on('other', null)), false, 'two that do not travel are not one');
	assert.equal(filesLabel(off('desk')), null);
	assert.deepEqual(filesLabel(desk), { synced: true, text: 'synced', why: '' });
	assert.equal(filesLabel(solo)?.why, 'this machine does not sync its workspaces');
	assert.equal(machinesText(['navi', 'desk', 'pupi']), 'navi, desk and pupi');
});
