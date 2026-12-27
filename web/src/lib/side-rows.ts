// The rows of the pane's session list out of what the hub tells: the open
// sessions with what runs under them, and the earlier ones.

import type { PastSession, Session } from './api/types';
import { plain, toolTitle } from './format';
import { movingNote } from './moving';
import { pastTitle } from './past';
import { folded, isAgent, label, shown, stub } from './session';
import { last, nest, since, type Kid, type SideRow, type Turn } from './side-list';

function turnOf(s: Session): Turn {
	if (s.activity === 'gone') return 'rest';
	if (s.activity === 'permission' || s.asks.length) return 'permission';
	if (s.activity === 'working') return 'working';
	return shown(s) === 'your_turn' ? 'your_turn' : 'rest';
}

function lineOf(s: Session): string {
	const moving = movingNote(s);
	if (moving) return moving;
	const ask = s.asks[0];
	if (ask?.kind === 'tool')
		return ask.description || s.waiting_for || `${ask.tool} ${ask.input[0]?.[1] ?? ''}`;
	if (ask?.kind === 'question') return ask.questions[0]?.question ?? 'Asks you something';
	if (ask?.kind === 'plan') return 'Shows you a plan';
	if (ask?.kind === 'project') return `Asks for the project ${ask.name}`;
	if (s.waiting_for) return s.waiting_for;
	if (s.activity === 'working')
		return s.tool ? toolTitle(s.tool) : plain(s.message?.text) || 'Thinking';
	return plain(s.reply?.text);
}

/** The subagents of a session, each before those it started itself. */
function agentsOf(s: Session, depth: number, by: string | null = null): Kid[] {
	const ids = new Set(s.subagents.map((a) => a.id));
	return s.subagents
		.filter((a) => (a.parent && ids.has(a.parent) ? a.parent : null) === by)
		.flatMap((a): Kid[] => [
			{
				id: a.id,
				title: a.description || a.agent_type || 'Subagent',
				agent: true,
				session: s.id,
				depth,
				turn: a.ended_at === null ? 'working' : 'rest',
				line: a.ended_at === null ? (a.tool ? toolTitle(a.tool) : '') : plain(a.said),
				running: a.ended_at === null,
				since: a.ended_at ?? a.started_at,
				started: a.started_at,
				ended: a.ended_at,
				tools: a.tools,
				href: `/sessions/${s.id}?agent=${encodeURIComponent(a.id)}`
			},
			...agentsOf(s, depth + 1, a.id)
		]);
}

/**
 * What runs under a session as one tree, each before what is under it.
 *
 * @param s - The session.
 * @param started - The sessions a session started, by its id.
 * @param above - The ids it is under: a circle ends there.
 * @returns Its subagents, then the sessions it started with their own.
 */
export function kidsOf(
	s: Session,
	started: Map<string, Session[]>,
	above: readonly string[] = []
): Kid[] {
	const depth = above.length;
	const path = [...above, s.id];
	const sessions = (started.get(s.id) ?? [])
		.filter((c) => !path.includes(c.id))
		.flatMap((c): Kid[] => {
			const turn = turnOf(c);
			return [
				{
					id: c.id,
					title: label(c),
					agent: false,
					session: c.id,
					depth,
					turn,
					line: lineOf(c),
					running: c.activity !== 'gone' && !c.asleep,
					since: c.activity_since,
					// NOTE: this run of it; one gone on with is older
					started: c.opened_at || c.started_at,
					ended: turn === 'rest' ? c.activity_since : null,
					tools: c.turn?.tools ?? 0,
					href: `/sessions/${c.id}`
				},
				...kidsOf(c, started, path)
			];
		});
	return [...agentsOf(s, depth), ...sessions];
}

/** Who started a session: the one that goes on for it when that one was
 * resumed as a copy. */
function starter(sessions: Session[]): (s: Session) => Session | undefined {
	const all = new Map(sessions.map((s) => [s.id, s]));
	const ids = new Set(all.keys());
	const copy = (s: Session) => (folded(s, ids) ? all.get(s.continued_as ?? '') : undefined);
	return (s) => {
		const by = isAgent(s) && s.parent ? all.get(s.parent) : undefined;
		const up = by && last(by, copy);
		return up?.id === s.id ? undefined : up;
	};
}

/** What runs under one session since your last prompt, among all the hub
 * follows. */
export function under(s: Session, all: Session[]): Kid[] {
	const above = starter(all);
	const started = new Map<string, Session[]>();
	for (const c of all) {
		const up = above(c);
		if (up) started.set(up.id, [...(started.get(up.id) ?? []), c]);
	}
	return since(kidsOf(s, started), s.prompt?.at ?? 0);
}

/**
 * The rows of the sessions the hub follows.
 *
 * @param sessions - The sessions in scope.
 * @param ended - Whether one that ended has a row too.
 * @returns A row each; a session Claude started is under the one it comes
 *   from, however far up, as long as that one has a row.
 */
export function openRows(sessions: Session[], ended: (s: Session) => boolean): SideRow[] {
	const ids = new Set(sessions.map((s) => s.id));
	const known = sessions.filter((s) => !stub(s) && !folded(s, ids));
	const byId = new Map(known.map((s) => [s.id, s]));
	const from = starter(sessions);
	const above = (s: Session) => byId.get(from(s)?.id ?? '');
	const listed = new Set(
		known.filter((s) => s.activity !== 'gone' || (!s.private_chat && !isAgent(s) && ended(s)))
	);
	const { tops, under } = nest(known, above, listed);
	return tops.map((s) => ({
		id: s.id,
		href: `/sessions/${s.id}`,
		title: label(s),
		workspace: s.workspace,
		project: s.project,
		host: s.host,
		turn: turnOf(s),
		running: s.activity !== 'gone' && !s.asleep,
		touched: s.prompt?.at ?? s.started_at,
		since: s.activity_since,
		line: lineOf(s),
		ctx: s.context_pct,
		private: s.private_chat,
		kids: since(kidsOf(s, under), s.prompt?.at ?? 0, true),
		parent: isAgent(s) ? s.parent : null
	}));
}

/** The row of an earlier session. */
export const pastRow = (s: PastSession): SideRow => ({
	id: s.id,
	href: s.known ? `/sessions/${s.id}` : `/sessions/past?id=${s.id}`,
	title: pastTitle(s),
	workspace: s.workspace,
	project: s.project,
	host: s.host,
	turn: 'rest',
	running: false,
	touched: s.prompted_at,
	since: s.last_at,
	line: plain(s.recap ?? s.last_reply),
	ctx: null,
	private: false,
	kids: [],
	parent: null
});
