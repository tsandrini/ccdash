// The rows of the pane's session list out of what the hub tells: the open
// sessions with what runs under them, and the earlier ones.

import type { PastSession, Session } from './api/types';
import { plain, toolTitle } from './format';
import { movingNote } from './moving';
import { pastTitle } from './past';
import { folded, isAgent, label, shown, stub } from './session';
import { nest, type Kid, type SideRow, type Turn } from './side-list';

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

/** Its subagents, and each session it started with what runs under that one. */
function kidsOf(s: Session, started: Map<string, Session[]>): Kid[] {
	const agents = s.subagents.map((a): Kid => ({
		id: a.id,
		title: a.description || a.agent_type || 'Subagent',
		turn: 'working',
		line: a.tool ? toolTitle(a.tool) : '',
		since: a.started_at,
		href: `/sessions/${s.id}`
	}));
	const sessions = (started.get(s.id) ?? []).flatMap((c): Kid[] => [
		{
			id: c.id,
			title: label(c),
			turn: turnOf(c),
			line: lineOf(c),
			since: c.activity_since,
			href: `/sessions/${c.id}`
		},
		...kidsOf(c, started)
	]);
	return [...agents, ...sessions];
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
	const above = (s: Session) => (isAgent(s) && s.parent ? byId.get(s.parent) : undefined);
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
		kids: kidsOf(s, under)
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
	kids: []
});
