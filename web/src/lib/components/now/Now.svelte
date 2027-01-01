<script lang="ts">
	// How things stand and what to do about it. On the left what waits for
	// the owner with the answer in place, what is at work, the conversations
	// to go on with, work to land and issues to start; on the right the
	// limits, the last day, the machines and what was written down. A part
	// with nothing in it is not there. A narrow page has them under each other.
	import { access } from '#lib/access.svelte.js';
	import { attention } from '#lib/attention.svelte.js';
	import { fetchNotes } from '#lib/api/index.js';
	import type { Session } from '#lib/api/types.js';
	import FirstSession from '#lib/components/app/FirstSession.svelte';
	import { ofSession } from '#lib/drafts.js';
	import { place as dirOf, plain, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { PRIORITY_RANK } from '#lib/notes.js';
	import { spots, STUCK_MS, threads } from '#lib/now.js';
	import { Paged } from '#lib/paged.svelte.js';
	import { proposals } from '#lib/proposals.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { busy, byAttention, folded, isAgent, label, stub, wantsOwner } from '#lib/session.js';
	import { openRows } from '#lib/side-rows.js';
	import { unitHref } from '#lib/workspace.js';
	import { workspaces } from '#lib/workspaces.svelte.js';
	import { useWorktrees } from '#lib/worktrees.svelte.js';
	import { holdsWork, removable, sessionWorktrees, tasksOf } from '#lib/worktrees.js';
	import AtWork from './AtWork.svelte';
	import LastDay from './LastDay.svelte';
	import Lately from './Lately.svelte';
	import Limits from './Limits.svelte';
	import Machines from './Machines.svelte';
	import NextUp from './NextUp.svelte';
	import Opening from './Opening.svelte';
	import PickUp from './PickUp.svelte';
	import Tidy from './Tidy.svelte';
	import ToLand from './ToLand.svelte';
	import Waiting, { type Want } from './Waiting.svelte';

	const TREES = 5;
	const ISSUES = 5;
	const SPOTS = 5;
	/** More stuck directories than these are one line. */
	const UNITS = 2;

	const place = (s: Session) =>
		s.project ?? (s.workspace ? live.wsName(s.workspace) : dirOf(s.cwd));

	const sessions = $derived.by(() => {
		const all = live.list.filter((s) => scope.covers(s));
		const ids = new Set(all.map((s) => s.id));
		return all.filter((s) => s.activity !== 'gone' && !stub(s) && !folded(s, ids));
	});
	const waiting = $derived(sessions.filter(wantsOwner).sort(byAttention));
	const rows = $derived(openRows(sessions, () => false));
	const working = $derived(
		rows
			.filter(
				(r) =>
					r.turn === 'working' || (r.turn === 'rest' && r.kids.some((k) => k.turn === 'working'))
			)
			.flatMap((row) => {
				const session = live.sessions.get(row.id);
				return session ? [{ row, session }] : [];
			})
	);

	/** The proposals for the workspaces picked, and those for everywhere. */
	const proposed = $derived(
		proposals.waiting.filter(
			({ entry }) =>
				entry.scope.at === 'everywhere' ||
				!scope.current.ws.length ||
				scope.current.ws.includes(entry.scope.workspace)
		)
	);
	const wants = $derived<Want[]>([
		...sessions
			.filter((s) => {
				const last = s.outbox?.at(-1);
				return last && !busy(s) && !wantsOwner(s) && live.now - last.at > STUCK_MS;
			})
			.map((s) => ({
				key: `outbox-${s.id}`,
				title: `${label(s)} has not taken your message`,
				line: plain(s.outbox?.at(-1)?.text),
				href: `/sessions/${s.id}`
			})),
		...workspaces.questions.map(({ card, machine }) => ({
			key: `dir-${card.id}-${machine.host}`,
			title: `Is the directory on ${machine.host} ${card.name}?`,
			line: 'A machine has a directory of that name and waits for your word.',
			href: `/workspaces#${card.id}`
		})),
		...(attention.units.length > UNITS
			? [
					{
						key: 'sync',
						title: `${attention.units.length} directories are stuck in the workspace sync`,
						line: attention.units.join(', '),
						href: '/workspace'
					}
				]
			: attention.units.map((unit) => ({
					key: `unit-${unit}`,
					title: `${unit} is stuck in the workspace sync`,
					line: 'The machines are not in step until you decide.',
					href: unitHref(unit)
				}))),
		...(attention.state
			? [
					{
						key: 'state',
						title: `${plural(attention.state, 'conflict')} in Claude’s own state`,
						line: 'Two machines changed the same file.',
						href: '/state'
					}
				]
			: [])
	]);

	const store = useWorktrees();
	const tasks = $derived(
		tasksOf(store.copies)
			.filter((t) => !scope.current.ws.length || scope.current.ws.includes(t.workspace))
			.filter(
				(t) =>
					!scope.current.hosts.length || t.copies.some((c) => scope.current.hosts.includes(c.host))
			)
	);
	const inUse = $derived(new Set(sessions.filter((s) => busy(s)).map((s) => s.id)));
	const toLand = $derived(
		tasks
			.filter((t) => holdsWork(t) && !t.sessions.some((id) => inUse.has(id)))
			.sort((a, b) => b.changedAt - a.changedAt)
	);

	const resting = $derived(
		sessions
			.filter((s) => !busy(s) && !wantsOwner(s) && !isAgent(s))
			.filter((s) => !working.some((w) => w.session.id === s.id))
			.map((s) => ({
				session: s,
				touched: s.prompt?.at ?? s.started_at,
				draft: live.drafts.get(`session:${s.id}`)?.text.trim() || null,
				trees: sessionWorktrees(s, store.copies).filter((c) => !removable(c)),
				issue: s.claim?.issue ?? null
			}))
	);
	const sorted = $derived(threads(resting, live.now));
	/** Begun in a session that is no longer open. */
	const lost = $derived(
		[...live.drafts.values()]
			.filter((d) => ofSession(d.key) && d.text.trim() && !d.editing)
			.filter((d) => {
				const s = live.sessions.get(d.key.slice(d.key.indexOf(':') + 1));
				return !s || s.activity === 'gone';
			})
			.sort((a, b) => b.updated_at - a.updated_at)
	);

	// NOTE: all of them: the hub does not sort notes by priority
	const open = new Paged({
		read: () => ({
			kind: 'issue',
			status: 'active',
			workspace: scope.params().workspace,
			limit: 1000
		}),
		fetch: fetchNotes,
		key: (i) => `${i.workspace}/${i.slug}`,
		needs: 'notes:read',
		notes: true
	});
	const stale = new Paged({
		read: () => ({ status: 'stale', workspace: scope.params().workspace, limit: 1 }),
		fetch: fetchNotes,
		key: (i) => `${i.workspace}/${i.slug}`,
		needs: 'notes:read',
		notes: true
	});
	const claimed = $derived(
		new Set(sessions.flatMap((s) => (s.claim?.issue ? [`${s.workspace}/${s.claim.issue}`] : [])))
	);
	const free = $derived(
		open.items
			.filter((i) => !claimed.has(`${i.workspace}/${i.slug}`))
			.sort(
				(a, b) =>
					PRIORITY_RANK[a.priority] - PRIORITY_RANK[b.priority] || b.updated_at - a.updated_at
			)
	);

	const hosts = $derived(
		live.hosts.filter((h) => !scope.current.hosts.length || scope.current.hosts.includes(h.name))
	);
	const starts = $derived(
		spots(
			live.list
				.filter((s) => scope.covers(s) && !isAgent(s))
				.map((s) => ({
					workspace: s.workspace,
					project: s.project ?? null,
					touched: s.prompt?.at ?? s.started_at
				})),
			SPOTS
		)
	);
	const count = $derived(waiting.length + proposed.length + wants.length);
	/** Nothing has happened on this hub yet. */
	const fresh = $derived(
		live.ready && !live.sessions.size && open.answer !== null && !open.total && !tasks.length
	);
</script>

{#if fresh}
	<FirstSession />
{:else if live.ready}
	<div class="@container/now">
		<div
			class="mx-auto grid max-w-7xl grid-cols-1 items-start gap-x-8 gap-y-6 p-3 pb-10 @3xl/now:p-4 @3xl/now:pb-10 @5xl/now:grid-cols-[minmax(0,1fr)_20rem]"
			data-testid="now"
		>
			<div class="flex min-w-0 flex-col gap-6">
				<Opening waiting={count} working={working.length} spots={starts} />
				{#if count}<Waiting sessions={waiting} {proposed} {wants} {place} />{/if}
				{#if working.length}<AtWork rows={working} {place} />{/if}
				{#if sorted.go.length}<PickUp threads={sorted.go} {place} />{/if}
				{#if toLand.length || free.length}
					<div
						class="grid grid-cols-1 items-start gap-6 {toLand.length && free.length
							? '@3xl/now:grid-cols-2 @5xl/now:grid-cols-1 @6xl/now:grid-cols-2'
							: ''}"
					>
						{#if toLand.length}<ToLand tasks={toLand.slice(0, TREES)} total={toLand.length} />{/if}
						{#if free.length}<NextUp
								issues={free.slice(0, ISSUES)}
								high={free.filter((i) => i.priority === 'high').length}
							/>{/if}
					</div>
				{/if}
				<Tidy
					old={sorted.old}
					drafts={access.limited ? [] : lost}
					empty={tasks.filter((t) => !holdsWork(t) && !t.sessions.some((id) => inUse.has(id)))
						.length}
					stale={stale.total}
					{place}
				/>
			</div>
			<aside
				class="grid min-w-0 grid-cols-1 items-start gap-6 @3xl/now:grid-cols-2 @5xl/now:grid-cols-1"
			>
				<Limits />
				<LastDay />
				{#if hosts.length}<Machines {hosts} {sessions} />{/if}
				<Lately />
			</aside>
		</div>
	</div>
{/if}
