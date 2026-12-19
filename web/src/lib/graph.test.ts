// The note graph's structure: the notes it hangs on, the links that hold
// it together, the groups it falls into, an outline around points.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	adjacency,
	clusterColour,
	clusterLegend,
	clusters,
	components,
	edgeKey,
	hubs,
	outline,
	skeleton
} from './graph.ts';

type Link = { src: number; dst: number };
const links = (...pairs: [number, number][]): Link[] => pairs.map(([src, dst]) => ({ src, dst }));
const range = (from: number, to: number) =>
	Array.from({ length: to - from + 1 }, (_, i) => from + i);
/** Every pair of the notes linked. */
const clique = (ids: number[]) =>
	ids.flatMap((a, i) => ids.slice(i + 1).map((b): [number, number] => [a, b]));
/** One note linked to each of the others. */
const star = (hub: number, leaves: number[]) => leaves.map((leaf): [number, number] => [hub, leaf]);

test('the hubs are the best connected notes, the lower id first among equals', () => {
	const edges = links(...star(1, [2, 3, 4]), ...star(5, [6, 7]), [8, 9]);
	const adj = adjacency(edges);
	assert.deepEqual(hubs(range(1, 10), adj, 3), [1, 5, 2]);
	assert.deepEqual(hubs(range(1, 10), adj, 0), []);
});

test('a note without a link is never a hub', () => {
	assert.deepEqual(hubs([1, 2, 3], adjacency(links([1, 2])), 5), [1, 2]);
});

test('the skeleton reaches every note of a part and has no link to spare', () => {
	const edges = links(...clique([1, 2, 3, 4]), [4, 5], [5, 6], [6, 4], [7, 8]);
	const ids = range(1, 9);
	const adj = adjacency(edges);
	const kept = skeleton(ids, edges, adj);
	const bones = edges.filter((e) => kept.has(edgeKey(e.src, e.dst)));
	const whole = components(ids, adj).map((part) => [...part].sort((a, b) => a - b));
	const held = components(ids, adjacency(bones)).map((part) => [...part].sort((a, b) => a - b));
	assert.deepEqual(held, whole);
	// a tree has one link fewer than notes: parts of 6, 2 and 1 notes
	assert.equal(kept.size, 5 + 1 + 0);
});

test('the skeleton goes through the best connected notes', () => {
	// 10 hangs on the hub 1 and on 7, a leaf of the hub 6
	const edges = links(...star(1, [2, 3, 4, 5]), ...star(6, [7, 8, 9]), [1, 6], [10, 1], [10, 7]);
	const kept = skeleton(range(1, 10), edges, adjacency(edges));
	assert.ok(kept.has(edgeKey(1, 10)));
	assert.ok(!kept.has(edgeKey(7, 10)));
	assert.ok(kept.has(edgeKey(1, 6)));
});

test('the skeleton is the same in whatever order the links come', () => {
	const edges = links(...clique([1, 2, 3, 4, 5]), ...star(5, [6, 7, 8]), [8, 1]);
	const ids = range(1, 8);
	const one = skeleton(ids, edges, adjacency(edges));
	const other = skeleton([...ids].reverse(), [...edges].reverse(), adjacency(edges));
	assert.deepEqual([...one].sort(), [...other].sort());
});

test('a link to a note that is not on show is not in the skeleton', () => {
	const edges = links([1, 2], [2, 99]);
	assert.deepEqual([...skeleton([1, 2], edges, adjacency(edges))], [edgeKey(1, 2)]);
});

test('two tight groups with one link between them are two clusters', () => {
	const edges = links(...clique([1, 2, 3, 4]), ...clique([5, 6, 7, 8]), [1, 5]);
	const found = clusters(range(1, 8), adjacency(edges));
	assert.deepEqual(
		found.all.map((c) => c.members),
		[
			[1, 2, 3, 4],
			[5, 6, 7, 8]
		]
	);
	// each is named by its best connected note: the one with the link across
	assert.deepEqual(
		found.all.map((c) => c.hub),
		[1, 5]
	);
	assert.equal(found.of.get(3), found.all[0]);
	assert.equal(found.of.get(8), found.all[1]);
});

test('two stars joined at their middles are two clusters', () => {
	const edges = links(...star(1, [2, 3, 4, 5]), ...star(6, [7, 8, 9, 10]), [1, 6]);
	const found = clusters(range(1, 10), adjacency(edges));
	assert.deepEqual(
		found.all.map((c) => c.members),
		[
			[1, 2, 3, 4, 5],
			[6, 7, 8, 9, 10]
		]
	);
});

test('the clusters are the biggest first, and a note without a link is in none', () => {
	const edges = links(...clique([1, 2, 3]), ...clique([4, 5, 6, 7, 8]), [10, 11]);
	const found = clusters(range(1, 12), adjacency(edges));
	assert.deepEqual(
		found.all.map((c) => [c.rank, c.members.length]),
		[
			[0, 5],
			[1, 3],
			[2, 2]
		]
	);
	assert.equal(found.of.get(9), undefined);
	assert.equal(found.of.get(12), undefined);
});

test('the clusters are the same in whatever order the notes come', () => {
	const edges = links(
		...clique([1, 2, 3, 4]),
		...clique([5, 6, 7, 8]),
		...star(9, [10, 11, 12, 13]),
		[4, 5],
		[8, 9],
		[13, 1]
	);
	const adj = adjacency(edges);
	const one = clusters(range(1, 13), adj).all.map((c) => c.members);
	const other = clusters(range(1, 13).reverse(), adj).all.map((c) => c.members);
	assert.deepEqual(one, other);
	assert.equal(one.length, 3);
});

test('a graph without a link has no cluster', () => {
	assert.deepEqual(clusters([1, 2, 3], adjacency([])).all, []);
});

test('a cluster wears a series colour by its size, the small ones share one', () => {
	const edges = links(...range(0, 7).map((i): [number, number] => [i * 2 + 1, i * 2 + 2]));
	const found = clusters(range(1, 16), adjacency(edges));
	assert.equal(found.all.length, 8);
	const colours = found.all.map(clusterColour);
	assert.equal(new Set(colours.slice(0, 6)).size, 6);
	assert.equal(colours[6], colours[7]);
	assert.equal(clusterColour(undefined), colours[7]);
	const legend = clusterLegend(found.all, (c) => `note ${c.hub}`);
	assert.equal(legend.length, 7);
	assert.equal(legend[0].label, 'note 1 (2)');
	assert.equal(legend[6].label, 'Smaller ones');
});

test('an outline goes around the points, not through those inside', () => {
	const corners: [number, number][] = [
		[0, 0],
		[4, 0],
		[4, 4],
		[0, 4]
	];
	const around = outline([...corners, [2, 2], [1, 3], [2, 0]]);
	assert.deepEqual(
		[...around].sort((a, b) => a[0] - b[0] || a[1] - b[1]),
		[...corners].sort((a, b) => a[0] - b[0] || a[1] - b[1])
	);
});

test('fewer than three points are their own outline', () => {
	assert.deepEqual(outline([[3, 1]]), [[3, 1]]);
	assert.deepEqual(
		outline([
			[3, 1],
			[0, 2]
		]),
		[
			[0, 2],
			[3, 1]
		]
	);
	assert.deepEqual(outline([]), []);
});
