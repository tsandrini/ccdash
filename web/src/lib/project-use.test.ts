import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ProjectUse } from './api/types.ts';
import { namedUses } from './project-use.ts';

const use = (workspace: string | null, project: string | null, cwd: string | null = null) =>
	({ workspace, project, cwd }) as ProjectUse;
const names = (uses: ProjectUse[]) =>
	namedUses(uses, (id) => (id === 'acme' ? 'Acme’s things' : id)).map((u) => u.label);

test('a row is called as its project, its workspace or its directory', () => {
	assert.deepEqual(
		names([
			use('acme', 'shop'),
			use('acme', null),
			use(null, null, '/home/me/notes'),
			use(null, null)
		]),
		['shop', 'Acme’s things', 'notes', 'Sessions no longer kept']
	);
});

test('two that would read the same say which one they are', () => {
	assert.deepEqual(
		names([
			use('acme', 'web'),
			use('work', 'web'),
			use('work', 'api'),
			use(null, null, '/home/me/notes'),
			use(null, null, '/srv/notes')
		]),
		['web (Acme’s things)', 'web (work)', 'api', '/home/me/notes', '/srv/notes']
	);
	assert.deepEqual(names([use('blog', 'blog'), use('blog', null)]), [
		'blog (blog)',
		'blog (the workspace)'
	]);
});
