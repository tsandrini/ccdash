// Typed fetchers over the hub's routes (`crates/hub/src/hub/http.rs`).

import { api, del, deleteJson, getJson, patchJson, postJson, putJson, query } from './client';
import type {
	AgentRun,
	HarnessDraft,
	HarnessEntry,
	HarnessFoundList,
	HarnessFoundView,
	HarnessImport,
	HarnessImported,
	HarnessList,
	HarnessMachines,
	HarnessReject,
	HarnessRemoval,
	HarnessRemovedAll,
	HarnessPublish,
	HarnessView,
	HarnessWritten,
	NewHarnessEntry,
	NewProject,
	MadeProject,
	ProjectCheck,
	Directories,
	RestoreProject,
	Restored,
	Renamed,
	RemovalView,
	RemoveProject,
	Removed,
	Attachment,
	AttachmentSource,
	Analytics,
	Answer,
	Changes,
	HostShells,
	Kept,
	HostWorktrees,
	Conversation,
	Coverage,
	Draft,
	Entry,
	HeldAction,
	HistoryEntry,
	HostStatus,
	Preview,
	Side,
	DeletedWorkspace,
	DeleteWorkspace,
	LookedAt,
	MadeWorkspace,
	MachineChoice,
	NewWorkspace,
	WorkspaceCard,
	WorkspaceCheck,
	WorkspaceConfig,
	WorkspaceDetail,
	WorkspaceMachine,
	WorkspaceRow,
	WorkspaceStats,
	WorkspaceUnitBody,
	WorkspaceView,
	Graph,
	History,
	Hit,
	Launch,
	LaunchBody,
	LimitTracks,
	LaunchTarget,
	Message,
	Note,
	NoteRef,
	NoteOp,
	NoteView,
	Page,
	Projects,
	Prompt,
	PushOutcome,
	PutNote,
	ReportList,
	PastPage,
	PathListing,
	Session,
	SettingHeld,
	Settings,
	Stats,
	Subscription,
	Keep,
	SyncStats,
	SyncView,
	Token,
	TokenChange,
	NewToken,
	Renew,
	Written,
	Skill
} from './types';
import type { ListQuery } from '../list';
import type { RangeQuery } from '../time-range';
import type { GrantBody } from '../permissions/grant';
import type { LimitBody } from '../permissions/sight';

export type { Unauthorized } from './client';
export * from './types';

/** `GET /sessions/{id}`: the first page carries the totals. */
export type SessionPage = {
	session: Session;
	conversation: Conversation;
	stats: Stats | null;
	/** `[ts, cpu %, memory bytes]` of the last hour. */
	resources: [number, number, number][] | null;
	messages: Message[] | null;
};

export const fetchSession = (id: string, params: { before?: number; limit?: number } = {}) =>
	getJson<SessionPage>(`sessions/${encodeURIComponent(id)}${query(params)}`);

/** What one subagent of a session was told, did and came back with. */
export const fetchAgentRun = (id: string, agent: string) =>
	getJson<AgentRun>(`sessions/${encodeURIComponent(id)}/agents/${encodeURIComponent(agent)}`);

export const renameSession = (id: string, title: string) =>
	postJson<{ session: Session }>(`sessions/${encodeURIComponent(id)}/title`, { title });

/** Pins the session's project (its notes' default); null lets its directory decide again. */
export const setSessionProject = (id: string, project: string | null) =>
	postJson<{ session: Session }>(`sessions/${encodeURIComponent(id)}/project`, { project });

/** A turn through the session's channel. */
export const replyTo = (id: string, text: string) =>
	postJson<{ session: Session }>(`sessions/${encodeURIComponent(id)}/reply`, { text });

/** Context for the session's next prompt. */
export const messageTo = (id: string, text: string) =>
	postJson<{ message: Message }>(`sessions/${encodeURIComponent(id)}/messages`, { text });

export const answerAsk = (id: string, ask: string, answer: Answer) =>
	postJson<{ session: Session }>(
		`sessions/${encodeURIComponent(id)}/asks/${encodeURIComponent(ask)}`,
		answer
	);

/** Starts a background session (or continues an ended one); the launch
 * moves on through `launch` updates on the stream. */
export const startLaunch = (body: LaunchBody) => postJson<{ launch: Launch }>('launches', body);

/** The machine this device sits on: the connected collector linking from
 * the same address as this request, if one does. */
export const fetchHere = () => getJson<{ host: string | null }>('here');

/** Keeps a draft on the hub (`session:<id>`, `start`, `issue:<slug>`,
 * `resume:<id>`); an empty text drops it. Every panel hears through the
 * stream. */
export const putDraft = (key: string, text: string) =>
	putJson<{ draft: Draft }>(`drafts/${encodeURIComponent(key)}`, { text });

/** Opens the draft in an editor on `host` (its collector's `[edit] command`);
 * the draft shows as editing until the editor closes with the text. */
export const editDraft = (key: string, host: string, text: string) =>
	postJson<{ draft: Draft }>(`drafts/${encodeURIComponent(key)}/edit`, { host, text });

/** Closes the editor open on the draft; the text stays. */
export const cancelEdit = (key: string) =>
	postJson<{ draft: Draft }>(`drafts/${encodeURIComponent(key)}/edit/cancel`, {});

/** What narrows the list of past sessions, beside what every list takes. */
export type PastQuery = ListQuery &
	RangeQuery & {
		/** Machines, comma-separated. */
		host?: string;
		/** The scope's workspaces, comma-separated. */
		workspace?: string;
		/** Facet keys (`ProjectCount.key`), comma-separated. */
		project?: string;
		/** Only conversations to go on with: none a script ran, none that goes on in a copy. */
		own?: 'true';
	};
/** The past sessions: every transcript on the hub, those that ran at some time in the range. */
export const fetchPast = (params: PastQuery) => getJson<PastPage>(`past${query(params)}`);

/** Connected hosts, their workspaces and the projects with notes and a directory there. */
export const fetchTargets = () => getJson<{ hosts: LaunchTarget[] }>('launch-targets');

/** The worktrees every machine last reported, with the sessions in them. */
export const fetchWorktrees = () => getJson<{ hosts: HostWorktrees[] }>('worktrees');

/** What a worktree holds that its base checkout lacks, read on its machine
 * now: the files and one diff, or without `diff` the files alone (a small
 * answer; `diff` is empty). Refused (409) while the machine is offline. */
export const fetchWorktreeChanges = (host: string, path: string, diff = true) =>
	getJson<Changes>(`worktrees/changes${query({ host, path, diff: diff ? undefined : 'false' })}`);

/** One file a worktree changed, with every line of it in its diff. Refused
 * (409) for a file that is not among the changes. */
export const fetchWorktreeFile = (host: string, path: string, file: string) =>
	getJson<Changes>(`worktrees/changes${query({ host, path, file })}`);

/** Removes a worktree on its machine. Refused (409) while it holds work. */
export const removeWorktree = (host: string, path: string) =>
	postJson<{ message: string }>('worktrees/remove', { host, path });

/** "Try it here": brings a worktree's changes into its repository's base
 * checkout on its machine, as uncommitted changes that follow it. Refused
 * (409) where the base checkout has work of its own in the same files. */
export const tryWorktree = (host: string, path: string) =>
	postJson<{ message: string }>('worktrees/try', { host, path });

/** "Put it back": takes a tried worktree's changes out of the base checkout. */
export const putBackWorktree = (host: string, path: string) =>
	postJson<{ message: string }>('worktrees/back', { host, path });

/** Opens a worktree's directory in the file manager of its machine, or shows
 * a file of it there. Refused (409) where that has no desktop. */
export const showWorktree = (host: string, path: string, file?: string) =>
	postJson<{ message: string }>('worktrees/show', { host, path, file });

/** A workspace, or a project of one, whose own settings are meant; neither is everywhere. */
export interface SettingsOf {
	workspace?: string;
	project?: string;
}

/** Every shared setting's value in effect at a place, with where each is
 * set and which narrower places inside it have their own. */
export const fetchSettings = (at: SettingsOf = {}) =>
	getJson<Settings>(`settings${query({ workspace: at.workspace, project: at.project })}`);

/** Sets one shared setting at a place. Refused (400) with the reason for a
 * value it does not take, or a place it is not set at. */
export const putSetting = (key: string, value: unknown, at: SettingsOf = {}) =>
	putJson<SettingHeld>(`settings/${encodeURIComponent(key)}`, { value, ...at });

/** Takes a setting's value at a place away: what the place above has, or
 * the default, is in effect there again. */
export const resetSetting = (key: string, at: SettingsOf = {}) =>
	del<SettingHeld>(
		`settings/${encodeURIComponent(key)}${query({ workspace: at.workspace, project: at.project })}`
	);

/** The shells tmux keeps on every machine, as last reported. */
export const fetchTerminals = () => getJson<{ hosts: HostShells[] }>('terminals');

/** A ticket for a new shell on `host`, in `cwd` (its home when that is no
 * directory there); good for one socket, for half a minute. */
export const openTerminal = (body: {
	host: string;
	cwd: string;
	cols: number;
	rows: number;
	title?: string;
	session?: string;
	/** Its own idle timeout, as of `setTerminalTimeout`. */
	timeout_mins?: number | null;
}) => postJson<{ id: string; ticket: string }>('terminals', body);

/** A ticket to join the kept shell `id`, beside whoever is on it. With
 * `take` it is used here from the start, and gets this size. */
export const attachTerminal = (
	id: string,
	body: { host: string; cols: number; rows: number; take: boolean }
) => postJson<{ ticket: string }>(`terminals/${encodeURIComponent(id)}/ticket`, body);

/** Ends a shell with everything running in it. */
export const killTerminal = (id: string, host: string) =>
	del<{ ended: string }>(`terminals/${encodeURIComponent(id)}${query({ host })}`);

export const renameTerminal = (id: string, host: string, title: string) =>
	postJson<{ renamed: string }>(`terminals/${encodeURIComponent(id)}/title`, { host, title });

/** Sets after how many idle minutes a shell is ended: 0 is never, null as
 * the shared setting says. */
export const setTerminalTimeout = (id: string, host: string, mins: number | null) =>
	postJson<{ timeout_mins: number | null }>(`terminals/${encodeURIComponent(id)}/timeout`, {
		host,
		mins
	});

/** The skills a composer offers after `/`: the host's and the workspace's. */
export const fetchSkills = (host: string, workspace: string | null) =>
	getJson<{ skills: Skill[] }>(`skills${query({ host, workspace })}`);

/** Where the paths of a prompt start: the directory of its session, or of
 * the workspace a new one starts in; on `host`. */
export type PathPlace = { session?: string; host?: string; workspace?: string | null };

/**
 * The names in a directory of a machine, for a path being typed.
 *
 * @param place - Where relative paths start.
 * @param dir - The typed path up to and with its last `/`.
 * @param name - The start of a name: only names that hold it.
 */
export const fetchPaths = (place: PathPlace, dir: string, name: string) =>
	getJson<PathListing>(`paths${query({ ...place, dir, name })}`);

export const fetchLaunch = (id: string) =>
	getJson<{ launch: Launch }>(`launches/${encodeURIComponent(id)}`);

/** `claude stop` (background) or SIGTERM (interactive) on the session's host. */
export const stopSession = (id: string) =>
	postJson<{ session: Session }>(`sessions/${encodeURIComponent(id)}/stop`, {});

/** Suspends a machine whose collector allows it; `force` even while sessions there work. */
export const suspendMachine = (host: string, force = false) =>
	postJson<{ host: HostStatus }>(`machines/${encodeURIComponent(host)}/suspend`, { force });

/** Locks the machine's graphical session (its collector must allow it). */
export const lockMachine = (host: string) =>
	postJson<{ host: HostStatus }>(`machines/${encodeURIComponent(host)}/lock`, {});

/** Sends wake-on-LAN magic packets to an offline machine. */
export const wakeMachine = (host: string) =>
	postJson<{ host: HostStatus }>(`machines/${encodeURIComponent(host)}/wake`, {});

/** Drops an offline machine from the hub's list until its collector connects again. */
export const forgetMachine = (host: string) => del<object>(`machines/${encodeURIComponent(host)}`);

/** Interrupts the turn: an open prompt is denied at once, else Claude stops at its next step. */
export const interruptSession = (id: string) =>
	postJson<{ session: Session }>(`sessions/${encodeURIComponent(id)}/interrupt`, {});

/** Sends the wrap-up prompt; the hub closes the session when that turn ends. */
export const resolveSession = (id: string) =>
	postJson<{ session: Session }>(`sessions/${encodeURIComponent(id)}/resolved`, {});

/** Takes the resolved mark back: the session stays open after its wrap-up. */
export const keepSessionOpen = (id: string) =>
	del<{ session: Session }>(`sessions/${encodeURIComponent(id)}/resolved`);

/** Marks the session ended on the hub (a ghost, an offline host). */
export const forgetSession = (id: string) =>
	postJson<{ session: Session }>(`sessions/${encodeURIComponent(id)}/forget`, {});

/** Focuses its window or attaches it in a terminal on its host. */
export const openSession = (id: string) =>
	postJson<{ session: Session }>(`sessions/${encodeURIComponent(id)}/open`, {});

/** Every machine's copy of Claude Code's state, and the open conflicts. */
export const fetchSync = () => getJson<SyncView>('sync');

/** The machine compares every file with the hub again. */
export const resyncHost = (host: string) =>
	postJson<{ ok: boolean }>(`sync/${encodeURIComponent(host)}/resync`, {});

/** Hides a conflict; the copy stays on its machine. */
export const dismissConflict = (id: number) => del<{ ok: boolean }>(`sync/conflicts/${id}`);

/** Asks the machine holding the copy to keep the hub's version (the copy
 * goes) or the copy (it replaces the hub's; the replaced one is kept). */
export const resolveConflict = (id: number, keep: Keep) =>
	postJson<{ ok: boolean }>(`sync/conflicts/${id}/resolve`, { keep });

/** Sizes by kind, project and session, and growth per day. */
export const fetchSyncStats = () => getJson<SyncStats>('sync/stats');

/** A unit id as a path: each segment encoded, the slashes kept. */
const unitPath = (unit: string) => unit.split('/').map(encodeURIComponent).join('/');

/** The workspace sync: hosts, units × hosts, new directories, conflicts,
 * held snapshots and the configuration. */
export const fetchWorkspace = () => getJson<WorkspaceView>('workspace');

/** Replaces the configuration; every collector gets the new setup at once. */
export const putWorkspaceConfig = (config: WorkspaceConfig) =>
	putJson<{ version: number }>('workspace/config', { config });

/** What a configuration would decide for every directory the hub knows. */
export const previewWorkspaceConfig = (config: WorkspaceConfig) =>
	postJson<Preview>('workspace/config/preview', { config });

/** Traffic, cost, transfers and growth over a span (`until` left out reaches now). */
export const fetchWorkspaceStats = (params: { since: number; until?: number }) =>
	getJson<WorkspaceStats>(`workspace/stats${query(params)}`);

/** What travels and what stays home, per machine and per directory. */
export const fetchWorkspaceCoverage = () => getJson<Coverage>('workspace/coverage');

/** Include, exclude, ignore, pause or resume a unit, set its overrides, or
 * make a host adopt its copy. */
export const workspaceUnitOp = (unit: string, body: WorkspaceUnitBody) =>
	postJson<{ ok: boolean }>(`workspace/units/${unitPath(unit)}`, body);

/** The snapshots of a unit across hosts, newest first. */
export const fetchUnitHistory = (unit: string, params: ListQuery = {}) =>
	getJson<Page<HistoryEntry>>(`workspace/history/${unitPath(unit)}${query(params)}`);

/** Applies or drops the held snapshot `commit` on its host. */
export const workspaceHeld = (host: string, unit: string, action: HeldAction, commit: string) =>
	postJson<{ ok: boolean }>(`workspace/held/${encodeURIComponent(host)}/${unitPath(unit)}`, {
		action,
		commit
	});

/** One side of a conflict wins on its host, or the conflict is dismissed. */
export const workspaceConflict = (id: number, action: 'mine' | 'theirs' | 'dismiss') =>
	postJson<{ ok: boolean }>(`workspace/conflicts/${id}`, { action });

/** One side of a conflict as text, as the hub's repository has it. */
export const fetchConflictBlob = async (id: number, side: Side) =>
	(await api(`workspace/conflicts/${id}/blob?side=${side}`)).text();

/** The host fetches and snapshots everything (or one unit) again. */
export const workspaceResync = (host: string, unit?: string) =>
	postJson<{ ok: boolean }>(`workspace/${encodeURIComponent(host)}/resync`, { unit });

/** The attachments kept on the hub, the bytes they take and the hub's bounds. */
export type AttachmentLimits = {
	max_image_mb: number;
	max_audio_mb: number;
	max_video_mb: number;
	max_file_mb: number;
	quota_mb: number;
	retention_days: number;
};
export type Attachments = {
	attachments: Attachment[];
	/** Files of the sources that were not asked for. */
	others: number;
	total_bytes: number;
	limits: AttachmentLimits;
};
/**
 * What the hub keeps, newest first.
 *
 * @param params - One session's files alone, and the sources to list (all
 *   of them when left out).
 */
export const fetchAttachments = (params: { session?: string; source?: AttachmentSource[] } = {}) =>
	getJson<Attachments>(
		`attachments${query({ session: params.session, source: params.source?.join(',') })}`
	);
export const pinAttachment = (id: string, pinned: boolean) =>
	patchJson<{ attachment: Attachment }>(`attachments/${id}`, { pinned });
export const deleteAttachment = (id: string) => del<{ removed: string }>(`attachments/${id}`);

/** The prompts of a session, a workspace or all of them, newest first, each text once. */
export const fetchPrompts = (params: ListQuery & { session?: string; workspace?: string }) =>
	getJson<Page<Prompt>>(`prompts${query(params)}`);

/** The devices and keys with a token; `bootstrap` when this one is on the configured token. */
export type Devices = { tokens: Token[]; bootstrap: boolean };
export const fetchTokens = () => getJson<Devices>('tokens');

/** A fresh device token: the link to open (shown this once) and its QR code. */
export type Pairing = { token: Token; url: string; svg: string };

/**
 * Makes a token for one more device, to be paired by its link.
 *
 * @param label - The device's name.
 * @param grant - What it may do (`grantBody`); an owner's when left out.
 * @param limit - The workspaces it sees (`limitBody`); what this token
 *   sees itself when left out.
 * @returns The token with its link and QR code. Refused (403) for a
 *   grant with what this token lacks itself, and for workspaces it does
 *   not see itself (that refusal names no permission).
 */
export const mintToken = (label: string, grant?: GrantBody, limit?: LimitBody) =>
	postJson<Pairing>('tokens', { label, ...grant, ...limit } satisfies NewToken);

/** A fresh key: its secret, shown this once. */
export type MintedKey = { token: Token; secret: string };

/**
 * Makes a key for a program.
 *
 * @param label - What uses it.
 * @param grant - What it may do (`grantBody`).
 * @param days - Its life; 0 is a key that lives until it is revoked.
 * @param limit - The workspaces it sees (`limitBody`); what this token
 *   sees itself when left out.
 * @returns The key with its secret. Refused (403) for a grant with what
 *   this token lacks itself, and for workspaces it does not see itself
 *   (that refusal names no permission).
 */
export const mintKey = (label: string, grant: GrantBody, days: number, limit?: LimitBody) =>
	postJson<MintedKey>('tokens', {
		label,
		kind: 'key',
		...grant,
		...limit,
		...(days > 0 ? { expires_in_days: days } : {})
	} satisfies NewToken);

export const relabelToken = (id: number, label: string) =>
	patchJson<{ token: Token }>(`tokens/${id}`, { label } satisfies TokenChange);

/**
 * Changes what a token may do, what it sees, or both; a stream it holds
 * open ends.
 *
 * @param id - The token.
 * @param change - What it holds from now on (`grantBody`) and the
 *   workspaces it sees (`limitChange`: null lifts the limit); what is left
 *   out stays as it is. One of the two at least.
 * @returns The token as it is now. Refused (403) for a grant with what
 *   this token lacks itself, for workspaces it does not see itself, and
 *   for a token that holds or sees more than it (the refusals about
 *   workspaces name no permission).
 */
export const regrantToken = (id: number, change: Partial<GrantBody> & Partial<LimitBody>) =>
	patchJson<{ token: Token }>(`tokens/${id}`, change satisfies TokenChange);

/**
 * Gives a key a new life, counted from now; also one past its expiry
 * while the hub keeps it.
 *
 * @param id - The key; a device's token is refused (422).
 * @param days - Its life; 0 is until it is revoked.
 * @returns The key as it is now.
 */
export const renewToken = (id: number, days: number) =>
	postJson<{ token: Token }>(
		`tokens/${id}/renew`,
		(days > 0 ? { expires_in_days: days } : {}) satisfies Renew
	);

/** Revokes the token and drops the device's push subscriptions. Refused
 * (403) for a token that holds more than this one. */
export const revokeToken = (id: number) =>
	del<{ revoked: boolean; subscriptions: number }>(`tokens/${id}`);

/** Ends this device's own token ("Sign out"): any token may. Refused (409)
 * on the hub's configured token, which is not kept on the hub. */
export const endSelf = () => del<{ revoked: boolean; subscriptions: number }>('me');

export const fetchHistory = (params: {
	since?: number;
	until?: number;
	workspace?: string;
	host?: string;
}) => getJson<History>(`history${query(params)}`);

/** `tz`: the viewer's offset from UTC in minutes, for the day buckets. */
export const fetchAnalytics = (params: {
	since?: number;
	until?: number;
	tz: number;
	workspace?: string;
	host?: string;
}) => getJson<Analytics>(`analytics${query(params)}`);

/** What the history holds, since when and how large; `measure` reads
 * every table's size anew, which takes a while on a large database. */
export const fetchKept = (measure = false) =>
	getJson<Kept>(`store${query({ measure: measure ? 'true' : undefined })}`);

/** The notes as a `.zip`: markdown with frontmatter and an `INDEX.md`. */
export async function exportNotes(notes: NoteRef[]): Promise<Blob> {
	const res = await api('notes/export', {
		method: 'POST',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify({ notes })
	});
	return res.blob();
}

/** Each limit's current window, for the Now page. */
export const fetchLimitTracks = () => getJson<LimitTracks>('limits');

/** What narrows a list of notes, beside what every list takes. */
export type NotesQuery = ListQuery & {
	/** Workspaces, comma-separated; none is all of them. */
	workspace?: string;
	/** Projects, comma-separated: `ws/project`, `ws/` for the notes of a
	 * whole workspace, or a name alone. */
	project?: string;
	/** Statuses, comma-separated. */
	status?: string;
};
export const fetchNotes = (params: NotesQuery & { kind?: string }) =>
	getJson<Page<Hit>>(`notes${query(params)}`);

/** The progress entries, newest first; `issue` for those on one issue. */
export const fetchProgress = (params: NotesQuery & { issue?: string }) =>
	getJson<Page<Entry>>(`progress${query(params)}`);

/** The reports with their files' facts, and what each filter would leave. */
export const fetchReports = (params: NotesQuery & RangeQuery) =>
	getJson<ReportList>(`reports${query(params)}`);

export const fetchProjects = (params: { workspace?: string }) =>
	getJson<Projects>(`projects${query(params)}`);

/** One workspace's notes and links; `status` as for notes. */
export const fetchGraph = (workspace: string, status?: string) =>
	getJson<Graph>(`graph${query({ workspace, status })}`);

const notePath = (ws: string, slug: string) =>
	`notes/${encodeURIComponent(ws)}/${encodeURIComponent(slug)}`;

/** The note with its links and backlinks, plus the body rendered. */
export type NotePage = NoteView & { html: string };
export const fetchNote = (ws: string, slug: string) => getJson<NotePage>(notePath(ws, slug));

/** Creates or replaces a note; 409 when `base_version` is behind. */
export const putNote = (ws: string, slug: string, body: PutNote) =>
	putJson<{ note: Note }>(notePath(ws, slug), body);

/** A tool operation (verify, issue_update, …) on the note. */
const reportPath = (ws: string, slug: string) =>
	`reports/${encodeURIComponent(ws)}/${encodeURIComponent(slug)}`;

/** A link the panel frames the report through (`/reports/-/view/…`), good for an hour. */
export const mintReportView = (ws: string, slug: string) =>
	postJson<{ url: string; expires_at: number }>(`${reportPath(ws, slug)}/view`, {});

/** The report's HTML, to keep or send on. */
export const fetchReportFile = async (ws: string, slug: string): Promise<Blob> =>
	(await api(`${reportPath(ws, slug)}/file`)).blob();

export const noteOp = (ws: string, slug: string, op: NoteOp) =>
	postJson<{ written: Written }>(`${notePath(ws, slug)}/op`, op);

export type PushInfo = { enabled: boolean; key: string | null; subscriptions: Subscription[] };
export const fetchPush = () => getJson<PushInfo>('push');

/** Hands the hub this browser's subscription, with the guess of whether
 * the device stands at a desk (taken while the hub has no answer yet). */
export const subscribePush = (subscription: PushSubscriptionJSON, desk: boolean) =>
	postJson<{ subscription: Subscription }>('push/subscriptions', { ...subscription, desk });

export const unsubscribePush = (endpoint: string) =>
	deleteJson<{ removed: number }>('push/subscriptions', { endpoint });

export type PushTestResult = PushOutcome & {
	id: number;
	endpoint: string;
	user_agent: string | null;
};
export const testPush = () => postJson<{ results: PushTestResult[] }>('push/test', {});

/** Which kinds of notification a subscribed device gets (null: every kind). */
export const setPushPrefs = (
	endpoint: string,
	prefs: { categories?: string[] | null; desk?: boolean }
) => putJson<{ ok: boolean }>('push/prefs', { endpoint, ...prefs });

/** Makes a project: its directory with an empty git repository on `host`,
 * or with `existing` the directory `host` has already, as it is. */
export const createProject = (body: NewProject) => postJson<MadeProject>('manage/projects', body);

/** How a name stands in a workspace and what every machine has there, each
 * asked now; compared with what `on` has. */
export const checkProject = (workspace: string, name: string, on?: string) =>
	getJson<ProjectCheck>(`manage/project-check${query({ workspace, name, on })}`);

/** The directories `host` has under a workspace (without `host`: the first
 * connected machine that has it), each a project, a removed one or neither. */
export const fetchDirectories = (workspace: string, host?: string) =>
	getJson<Directories>(`manage/directories/${encodeURIComponent(workspace)}${query({ host })}`);

/** Brings a removed project back, with the notes its removal archived or
 * without; `host` makes its directory anew when no machine has it. */
export const restoreProject = (workspace: string, name: string, body: RestoreProject) =>
	postJson<Restored>(
		`manage/projects/${encodeURIComponent(workspace)}/${encodeURIComponent(name)}/restore`,
		body
	);

/** What removing a project would touch, asked of every machine now. */
export const fetchRemoval = (workspace: string, name: string) =>
	getJson<RemovalView>(
		`manage/projects/${encodeURIComponent(workspace)}/${encodeURIComponent(name)}`
	);

export const removeProject = (workspace: string, name: string, body: RemoveProject) =>
	postJson<Removed>(
		`manage/projects/${encodeURIComponent(workspace)}/${encodeURIComponent(name)}/remove`,
		body
	);

/** A download of the project's notes (`notes`) or the hub's copy of its
 * repository (`bundle`), with the device's token. */
export async function projectArchive(
	workspace: string,
	name: string,
	what: 'notes' | 'bundle'
): Promise<Blob> {
	const res = await api(
		`manage/projects/${encodeURIComponent(workspace)}/${encodeURIComponent(name)}/${what}`
	);
	return res.blob();
}

export const renameProject = (workspace: string, name: string, to: string) =>
	postJson<Renamed>(
		`manage/projects/${encodeURIComponent(workspace)}/${encodeURIComponent(name)}/rename`,
		{ to }
	);

const workspaceAt = (id: string) => `manage/workspaces/${encodeURIComponent(id)}`;

/** Every workspace, archived ones too, in the order they were added, with
 * how each stands on the machines as they said last. */
export const fetchWorkspaces = () => getJson<WorkspaceCard[]>('manage/workspaces');

/** What `host` has at `path` (`~`, `~/…` or a whole path), and whether a
 * workspace can be there. */
export const lookAt = (host: string, path: string) =>
	getJson<LookedAt>(`manage/directory${query({ host, path })}`);

/** What stands in the way of a workspace that is being typed, and what
 * every machine has where it would be. */
export const checkWorkspace = (typed: {
	identifier?: string;
	name?: string;
	on: string;
	directory?: string;
}) => getJson<WorkspaceCheck>(`manage/workspace-check${query(typed)}`);

/** Makes a workspace, with what each machine does about it. */
export const createWorkspace = (body: NewWorkspace) =>
	postJson<MadeWorkspace>('manage/workspaces', body);

/** What the hub keeps of a workspace and how it stands on the machines,
 * each asked now. */
export const fetchWorkspaceDetail = (id: string) => getJson<WorkspaceDetail>(workspaceAt(id));

/** Asks the machines about a workspace again. */
export const lookForWorkspace = (id: string) =>
	postJson<WorkspaceMachine[]>(`${workspaceAt(id)}/look`, {});

/** Says what `host` does about a workspace; how it stands everywhere then. */
export const sayOnMachine = (id: string, host: string, body: MachineChoice) =>
	postJson<WorkspaceMachine[]>(`${workspaceAt(id)}/machines/${encodeURIComponent(host)}`, body);

/** Calls a workspace otherwise; its identifier stays. */
export const renameWorkspace = (id: string, name: string) =>
	postJson<WorkspaceRow>(`${workspaceAt(id)}/rename`, { name });

export const archiveWorkspace = (id: string, confirm: string) =>
	postJson<WorkspaceRow>(`${workspaceAt(id)}/archive`, { confirm });

/** Brings an archived workspace back; `confirm` is its identifier, typed. */
export const restoreWorkspace = (id: string, confirm: string) =>
	postJson<WorkspaceRow>(`${workspaceAt(id)}/restore`, { confirm });

/** Deletes what the hub keeps of a workspace; the answer says which
 * directories are left on the machines. */
export const deleteWorkspace = (id: string, body: DeleteWorkspace) =>
	postJson<DeletedWorkspace>(`${workspaceAt(id)}/delete`, body);

/** A workspace's notes as a zip, an archived one's too. */
export async function workspaceNotes(id: string): Promise<Blob> {
	return (await api(`${workspaceAt(id)}/notes`)).blob();
}

/** The instructions and skills the hub keeps, each with its published
 * version and the drafts that wait; with `removed` the removed ones too. */
export const fetchHarness = (removed = false) =>
	getJson<HarnessList>(`harness${query({ removed: removed ? 1 : undefined })}`);

/** One entry in full: its versions, its log, and the files and warnings
 * of `version` (without one: of the published version). */
export const fetchHarnessEntry = (id: number, version?: number | null) =>
	getJson<HarnessView>(`harness/${id}${query({ version })}`);

/** Makes an entry with its first draft. */
export const createHarnessEntry = (body: NewHarnessEntry) =>
	postJson<HarnessWritten>('harness', body);

/** A change to an entry, as a draft: all of the new version's files. */
export const draftHarness = (id: number, body: HarnessDraft) =>
	postJson<HarnessWritten>(`harness/${id}/versions`, body);

const harnessVersion = (id: number, version: number) => `harness/${id}/versions/${version}`;

/** An old version again, as a draft on what is published now. */
export const restoreHarness = (id: number, version: number, note: string | null = null) =>
	postJson<HarnessWritten>(`${harnessVersion(id, version)}/restore`, { note });

/** Publishes a draft. Refused (409, `ApiError.body`) when another version
 * is published than the draft was made from and `over` does not name it
 * (`HarnessStale`), or when the entry was removed since and `back` is not
 * set (`HarnessRemoved`). */
export const publishHarness = (id: number, version: number, body: HarnessPublish) =>
	postJson<HarnessWritten>(`${harnessVersion(id, version)}/publish`, body);

/** Rejects a draft; `note` reaches the session that made it with its next
 * prompt. */
export const rejectHarness = (id: number, version: number, note?: string) =>
	postJson<HarnessWritten>(`${harnessVersion(id, version)}/reject`, {
		note: note ?? null
	} satisfies HarnessReject);

/** Takes back a draft; only for the token that made it. */
export const withdrawHarness = (id: number, version: number) =>
	postJson<HarnessWritten>(`${harnessVersion(id, version)}/withdraw`, {});

/** Removes an entry: its history stays. */
export const removeHarness = (id: number) => del<HarnessEntry>(`harness/${id}`);

/** Removes several entries, all of them or none; the answer names the ones
 * it removed, not one that was removed already. */
export const removeHarnessAll = (ids: number[]) =>
	postJson<HarnessRemovedAll>('harness/remove', { ids } satisfies HarnessRemoval);

/** How each entry stands on each machine: written there, or why not. */
export const fetchHarnessMachines = () => getJson<HarnessMachines>('harness/machines');

/** What the machines found on disk of the files Claude Code reads: each
 * `CLAUDE.md`, rule and skill with its copies and how each stands to the
 * hub's entries. */
export const fetchHarnessFound = () => getJson<HarnessFoundList>('harness/found');

/** One copy in full: its files as an entry would hold them, and what a
 * version of them would be told. 404 for one no machine has any more. */
export const fetchHarnessFoundCopy = (id: number) =>
	getJson<HarnessFoundView>(`harness/found/${id}`);

/** Makes a draft of each copy named, and with `publish` publishes it in
 * the same step. Every item is answered by itself: one that is refused
 * stops no other. */
export const importHarnessFound = (body: HarnessImport) =>
	postJson<HarnessImported>('harness/found/import', body);
