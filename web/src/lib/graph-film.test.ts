// A film of the note graph: what its file is called, what a browser
// without a recorder offers, which picture sizes there are.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { FILM_SIZES, filmKinds, filmName } from './graph-film.ts';

test("a film's file is named by its title", () => {
	assert.equal(filmName('How my notes have grown', 'home', 'mp4'), 'how-my-notes-have-grown.mp4');
	assert.equal(filmName('  Čau, světe!  ', 'home', 'webm'), 'cau-svete.webm');
});

test('without a title it is named by the place', () => {
	assert.equal(filmName('', 'home', 'mp4'), 'graph-home.mp4');
	assert.equal(filmName('', '', 'mp4'), 'graph.mp4');
});

test('a title of no letter or digit still gives a name', () => {
	assert.equal(filmName('!!!', 'home', 'mp4'), 'graph.mp4');
	assert.equal(filmName('a'.repeat(200), 'home', 'mp4').length, 60 + '.mp4'.length);
});

test('where there is no video encoder there is no kind of film', async () => {
	assert.deepEqual(await filmKinds(), []);
});

test('every picture has even sides, as the video kinds ask', () => {
	for (const { width, height } of Object.values(FILM_SIZES)) {
		assert.equal(width % 2, 0);
		assert.equal(height % 2, 0);
	}
});
