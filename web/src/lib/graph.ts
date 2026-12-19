// What the note graph computes: who is linked to whom, a note's surroundings,
// the way between two notes, the isolated notes and the separate parts, the
// colour and size scales, and which titles fit on screen. No DOM here, so
// the views (2D and 3D) share it and it runs under `node` alone.

import type { Graph, GraphEdge, GraphNode, LinkKind, NoteKind } from './api/types';

export type Adjacency = Map<number, Set<number>>;

/** Links as an undirected graph: to explore, a link is a link either way. */
export function adjacency(edges: Pick<GraphEdge, 'src' | 'dst'>[]): Adjacency {
	const adj: Adjacency = new Map();
	const add = (a: number, b: number) => {
		let set = adj.get(a);
		if (!set) adj.set(a, (set = new Set()));
		set.add(b);
	};
	for (const { src, dst } of edges) {
		if (src === dst) continue;
		add(src, dst);
		add(dst, src);
	}
	return adj;
}

export const degree = (adj: Adjacency, id: number) => adj.get(id)?.size ?? 0;

/** `start` and everything within `depth` links of it. */
export function neighbourhood(start: number, depth: number, adj: Adjacency): Set<number> {
	const seen = new Set([start]);
	let ring = [start];
	for (let d = 0; d < depth && ring.length; d++) {
		const next: number[] = [];
		for (const id of ring) {
			for (const other of adj.get(id) ?? []) {
				if (!seen.has(other)) {
					seen.add(other);
					next.push(other);
				}
			}
		}
		ring = next;
	}
	return seen;
}

/** The fewest links from `from` to `to`, both ends included; null if none. */
export function shortestPath(from: number, to: number, adj: Adjacency): number[] | null {
	if (from === to) return [from];
	const came = new Map<number, number>([[from, from]]);
	let ring = [from];
	while (ring.length) {
		const next: number[] = [];
		for (const id of ring) {
			for (const other of adj.get(id) ?? []) {
				if (came.has(other)) continue;
				came.set(other, id);
				if (other === to) {
					const path = [to];
					while (path[0] !== from) path.unshift(came.get(path[0])!);
					return path;
				}
				next.push(other);
			}
		}
		ring = next;
	}
	return null;
}

/** The separate parts of the graph, largest first. */
export function components(ids: number[], adj: Adjacency): number[][] {
	const seen = new Set<number>();
	const parts: number[][] = [];
	for (const id of ids) {
		if (seen.has(id)) continue;
		const part = [...neighbourhood(id, Infinity, adj)];
		for (const member of part) seen.add(member);
		parts.push(part);
	}
	return parts.sort((a, b) => b.length - a.length);
}

/** An undirected key for the link between two notes. */
export const edgeKey = (a: number, b: number) => (a < b ? `${a}-${b}` : `${b}-${a}`);

/** The links along a path, as `edgeKey`s. */
export function pathEdges(path: number[]): Set<string> {
	return new Set(path.slice(1).map((id, i) => edgeKey(path[i], id)));
}

// --- scales ------------------------------------------------------------------

/** Series colours for projects, in order; the rest fold into `OTHER`. They
 * are the raw theme variables, so every scheme recolours them. */
const SERIES = [
	'var(--working)',
	'var(--permission)',
	'var(--your-turn)',
	'var(--series-4)',
	'var(--series-5)',
	'var(--series-6)'
];
const OTHER = 'var(--muted-foreground)';
const RAMP = [1, 2, 3, 4, 5, 6].map((step) => `var(--seq-${step})`);

export type Swatch = { label: string; colour: string };

/**
 * A colour per project, the biggest first, from every note of the workspace
 * rather than the filtered ones, so filtering never repaints a project.
 */
export function projectColours(nodes: GraphNode[]): { of: Map<string, string>; legend: Swatch[] } {
	const counts = new Map<string, number>();
	for (const n of nodes) counts.set(n.project ?? '', (counts.get(n.project ?? '') ?? 0) + 1);
	const names = [...counts.keys()].sort(
		(a, b) => counts.get(b)! - counts.get(a)! || a.localeCompare(b)
	);
	const of = new Map(names.map((name, i) => [name, SERIES[i] ?? OTHER]));
	const legend = names
		.slice(0, SERIES.length)
		.map((name, i) => ({ label: name || 'Workspace-wide', colour: SERIES[i] }));
	if (names.length > SERIES.length) legend.push({ label: 'Other', colour: OTHER });
	return { of, legend };
}

/** The ramp's colour for a value: six steps by rank, so one huge outlier
 * does not leave everything else in the first step. */
export function rankScale(values: number[]): (value: number) => string {
	const sorted = [...values].sort((a, b) => a - b);
	if (!sorted.length) return () => RAMP[0];
	return (value) => {
		let low = 0;
		let high = sorted.length;
		while (low < high) {
			const mid = (low + high) >> 1;
			if (sorted[mid] < value) low = mid + 1;
			else high = mid;
		}
		return RAMP[Math.min(RAMP.length - 1, Math.floor((low / sorted.length) * RAMP.length))];
	};
}

// --- structure ---------------------------------------------------------------
// The shape of the graph: the notes it hangs on, the links that hold it
// together, the groups it falls into.

/**
 * The best connected notes.
 *
 * @param ids - The notes on show.
 * @param adj - Their links.
 * @param count - How many at most.
 * @returns Their ids, the most links first (equal: the lower id); a note
 *   without a link is never one.
 */
export function hubs(ids: number[], adj: Adjacency, count: number): number[] {
	if (count <= 0) return [];
	return ids
		.filter((id) => degree(adj, id) > 0)
		.sort((a, b) => degree(adj, b) - degree(adj, a) || a - b)
		.slice(0, count);
}

/**
 * The links that hold the graph together: of every connected part a tree
 * that reaches each of its notes, built from the links between the best
 * connected notes first (a maximum spanning forest by the links at both
 * ends). Every note stays reachable through it; nothing in it is a detour.
 *
 * @param ids - The notes on show.
 * @param edges - The links on show.
 * @param adj - The same links, by note.
 * @returns The keys (`edgeKey`) of the links in it.
 */
export function skeleton(
	ids: number[],
	edges: Pick<GraphEdge, 'src' | 'dst'>[],
	adj: Adjacency
): Set<string> {
	const root = new Map(ids.map((id) => [id, id]));
	const find = (id: number): number => {
		let at = id;
		while (root.get(at) !== at) at = root.get(at)!;
		// NOTE: path compression, or a long chain makes every later find walk it
		for (let step = id; step !== at;) {
			const next = root.get(step)!;
			root.set(step, at);
			step = next;
		}
		return at;
	};
	const weight = (e: Pick<GraphEdge, 'src' | 'dst'>) => degree(adj, e.src) + degree(adj, e.dst);
	const kept = new Set<string>();
	const ordered = edges
		.filter((e) => e.src !== e.dst && root.has(e.src) && root.has(e.dst))
		.sort(
			(a, b) => weight(b) - weight(a) || edgeKey(a.src, a.dst).localeCompare(edgeKey(b.src, b.dst))
		);
	for (const e of ordered) {
		const [a, b] = [find(e.src), find(e.dst)];
		if (a === b) continue;
		root.set(a, b);
		kept.add(edgeKey(e.src, e.dst));
	}
	return kept;
}

/** A group of notes that link to one another more than to the rest. */
export type Cluster = {
	/** Its place by size: 0 is the biggest. */
	rank: number;
	members: number[];
	/** Its best connected note, which names it. */
	hub: number;
};

/** How often every note may change its group in one pass, at most. */
const ROUNDS = 30;
/** How many times groups are taken as notes and moved again, at most. */
const LEVELS = 12;
/** Two gains closer than this are the same gain. */
const SAME = 1e-9;

/**
 * One pass of moving every note to the neighbouring group that gains the
 * most modularity, until none moves.
 *
 * @param links - Per note, the weight of the link to each other note; under
 *   its own index, the weight of the links inside it (a group taken as a note).
 * @param total - Twice the weight of all links.
 * @returns The group of every note, or null when no note moved.
 */
function settle(links: Map<number, number>[], total: number): number[] | null {
	const group = links.map((_, i) => i);
	const weight = links.map((own, i) => {
		let sum = 0;
		for (const [j, w] of own) sum += j === i ? 2 * w : w;
		return sum;
	});
	const inGroup = [...weight];
	let moved = false;
	for (let round = 0; round < ROUNDS; round++) {
		let changed = false;
		for (let i = 0; i < links.length; i++) {
			const own = group[i];
			const towards = new Map<number, number>();
			for (const [j, w] of links[i]) {
				if (j !== i) towards.set(group[j], (towards.get(group[j]) ?? 0) + w);
			}
			inGroup[own] -= weight[i];
			const gain = (g: number) => (towards.get(g) ?? 0) - (inGroup[g] * weight[i]) / total;
			let best = own;
			let most = gain(own);
			for (const g of towards.keys()) {
				const here = gain(g);
				// NOTE: the lower group on a tie, so the links' order never decides
				if (here > most + SAME || (best !== own && Math.abs(here - most) <= SAME && g < best)) {
					best = g;
					most = here;
				}
			}
			inGroup[best] += weight[i];
			if (best !== own) {
				group[i] = best;
				changed = true;
			}
		}
		if (!changed) break;
		moved = true;
	}
	return moved ? group : null;
}

/**
 * The groups the graph falls into, by modularity (the Louvain method):
 * every note moves to the neighbouring group that gains the most, the
 * groups are then taken as notes and moved again, until nothing gains.
 * The same graph gives the same groups, in whatever order it comes.
 *
 * @param ids - The notes on show.
 * @param adj - Their links.
 * @returns The groups of two notes or more, the biggest first, and which
 *   group a note is in; a note without a group is in neither.
 */
export function clusters(
	ids: number[],
	adj: Adjacency
): { all: Cluster[]; of: Map<number, Cluster> } {
	const sorted = [...ids].sort((a, b) => a - b);
	const place = new Map(sorted.map((id, i) => [id, i]));
	let members = sorted.map((id) => [id]);
	let links = sorted.map((id) => {
		const own = new Map<number, number>();
		for (const other of adj.get(id) ?? []) {
			const j = place.get(other);
			if (j !== undefined && other !== id) own.set(j, 1);
		}
		return own;
	});
	const total = links.reduce((sum, own) => sum + own.size, 0);
	for (let level = 0; level < LEVELS && total > 0; level++) {
		const group = settle(links, total);
		if (!group) break;
		const index = new Map<number, number>();
		for (const g of group) if (!index.has(g)) index.set(g, index.size);
		const merged = Array.from({ length: index.size }, () => [] as number[]);
		const between = Array.from({ length: index.size }, () => new Map<number, number>());
		links.forEach((own, i) => {
			const a = index.get(group[i])!;
			merged[a].push(...members[i]);
			for (const [j, w] of own) {
				const b = index.get(group[j])!;
				// NOTE: a link inside a group is met from both its ends
				const add = i !== j && a === b ? w / 2 : w;
				between[a].set(b, (between[a].get(b) ?? 0) + add);
			}
		});
		members = merged;
		links = between;
	}
	const all = members
		.filter((m) => m.length > 1)
		.map((m) => m.sort((a, b) => a - b))
		.sort((a, b) => b.length - a.length || a[0] - b[0])
		.map((m, rank) => ({ rank, members: m, hub: hubs(m, adj, 1)[0] ?? m[0] }));
	const of = new Map<number, Cluster>();
	for (const c of all) for (const id of c.members) of.set(id, c);
	return { all, of };
}

/** What of the graph's structure a view draws over it; null is "not this". */
export type GraphShape = {
	/** The keys (`edgeKey`) of the links that hold the graph together. */
	skeleton: Set<string> | null;
	/** The notes to mark and always title. */
	hubs: Set<number> | null;
	/** The clusters to outline. */
	groups: { key: number; colour: string; members: number[] }[] | null;
};

/** A cluster's colour: the series' in order, the rest fold into one. */
export const clusterColour = (cluster: Cluster | undefined) =>
	cluster ? (SERIES[cluster.rank] ?? OTHER) : OTHER;

/**
 * The legend of a colouring by cluster.
 *
 * @param all - The clusters, the biggest first.
 * @param name - What a cluster is called: its best connected note's title.
 */
export function clusterLegend(all: Cluster[], name: (cluster: Cluster) => string): Swatch[] {
	const legend = all.slice(0, SERIES.length).map((c) => ({
		label: `${name(c)} (${c.members.length})`,
		colour: SERIES[c.rank]
	}));
	if (all.length > SERIES.length) legend.push({ label: 'Smaller ones', colour: OTHER });
	return legend;
}

/**
 * The convex outline around points (Andrew's monotone chain).
 *
 * @param points - Any number of them, in any order.
 * @returns The corners, counter-clockwise; fewer than three points come
 *   back as they are.
 */
export function outline(points: [number, number][]): [number, number][] {
	const sorted = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
	if (sorted.length < 3) return sorted;
	const cross = (o: [number, number], a: [number, number], b: [number, number]) =>
		(a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
	const half = (list: [number, number][]) => {
		const out: [number, number][] = [];
		for (const p of list) {
			while (out.length >= 2 && cross(out[out.length - 2], out[out.length - 1], p) <= 0) out.pop();
			out.push(p);
		}
		out.pop();
		return out;
	};
	return [...half(sorted), ...half(sorted.reverse())];
}

// --- labels ------------------------------------------------------------------

/** A title that may be drawn, with its anchor on screen. */
export type LabelCandidate = {
	id: number;
	x: number;
	y: number;
	text: string;
	/** Higher goes first. */
	rank: number;
	/** Always drawn: the hovered or selected note. */
	must?: boolean;
};

const CHAR_PX = 5.4;
const LINE_PX = 13;
const CELL_PX = 64;

/**
 * Which titles to draw so that none overlap: greedily by rank, on a grid of
 * cells so it stays linear in the number of notes. Anchors are centred above
 * the note; those off screen are skipped.
 */
export function placeLabels(
	candidates: LabelCandidate[],
	width: number,
	height: number,
	max: number
): Set<number> {
	const grid = new Map<number, [number, number, number, number][]>();
	const cells = (x0: number, y0: number, x1: number, y1: number) => {
		const out: number[] = [];
		for (let cx = Math.floor(x0 / CELL_PX); cx <= Math.floor(x1 / CELL_PX); cx++) {
			for (let cy = Math.floor(y0 / CELL_PX); cy <= Math.floor(y1 / CELL_PX); cy++) {
				out.push(cx * 100_003 + cy);
			}
		}
		return out;
	};
	const shown = new Set<number>();
	const ordered = [...candidates].sort(
		(a, b) => Number(b.must ?? false) - Number(a.must ?? false) || b.rank - a.rank
	);
	for (const c of ordered) {
		if (!c.must && shown.size >= max) break;
		const half = (c.text.length * CHAR_PX) / 2;
		const box: [number, number, number, number] = [c.x - half, c.y - LINE_PX, c.x + half, c.y];
		const inView = box[2] > 0 && box[0] < width && box[3] > 0 && box[1] < height;
		if (!inView && !c.must) continue;
		const keys = cells(box[0], box[1], box[2], box[3]);
		const hits = keys.some((key) =>
			grid.get(key)?.some((b) => box[0] < b[2] && box[2] > b[0] && box[1] < b[3] && box[3] > b[1])
		);
		if (hits && !c.must) continue;
		for (const key of keys) {
			const bucket = grid.get(key);
			if (bucket) bucket.push(box);
			else grid.set(key, [box]);
		}
		shown.add(c.id);
	}
	return shown;
}

// --- what is shown -----------------------------------------------------------

export type OrphanFilter = 'all' | 'hide' | 'only';

export type GraphFilter = {
	kinds: Record<NoteKind, boolean>;
	/** A project, `''` for workspace-wide notes; null is every project. */
	project: string | null;
	/** Notes created after this are not there yet; null is all of them. */
	until: number | null;
	links: Record<LinkKind, boolean>;
	orphans: OrphanFilter;
	/** The local graph: only what is within `depth` links of this note. */
	focus: number | null;
	depth: number;
	/** With `only`, just these notes and their links. */
	matches: Set<number> | null;
	only: boolean;
};

export type Shown = { nodes: GraphNode[]; edges: GraphEdge[]; adj: Adjacency };

/**
 * Applies the filters in the order they mean something: what exists at all
 * (kind, project, time, link kinds), then the local graph within that, then
 * isolated notes, which are judged by the links left, then the search.
 */
export function shownGraph(graph: Graph, filter: GraphFilter): Shown {
	let nodes = graph.nodes.filter(
		(n) =>
			filter.kinds[n.kind] &&
			(filter.project === null || (n.project ?? '') === filter.project) &&
			(filter.until === null || n.created_at <= filter.until)
	);
	const within = (list: GraphEdge[], ids: Set<number>) =>
		list.filter((e) => ids.has(e.src) && ids.has(e.dst));
	let edges = within(
		graph.edges.filter((e) => filter.links[e.kind]),
		new Set(nodes.map((n) => n.id))
	);
	if (filter.focus !== null && nodes.some((n) => n.id === filter.focus)) {
		const near = neighbourhood(filter.focus, filter.depth, adjacency(edges));
		nodes = nodes.filter((n) => near.has(n.id));
		edges = within(edges, near);
	}
	if (filter.orphans !== 'all') {
		const adj = adjacency(edges);
		const wanted = filter.orphans === 'only';
		nodes = nodes.filter((n) => n.id === filter.focus || (degree(adj, n.id) === 0) === wanted);
		edges = within(edges, new Set(nodes.map((n) => n.id)));
	}
	if (filter.only && filter.matches) {
		const { matches } = filter;
		nodes = nodes.filter((n) => matches.has(n.id));
		edges = within(edges, matches);
	}
	return { nodes, edges, adj: adjacency(edges) };
}

export const indexById = (nodes: GraphNode[]) => new Map(nodes.map((n) => [n.id, n]));

export const slugIndex = (nodes: GraphNode[]) => new Map(nodes.map((n) => [n.slug, n.id]));
