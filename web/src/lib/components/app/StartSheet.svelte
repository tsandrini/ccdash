<script lang="ts">
	// Starts a background session (`claude --bg` on a connected host, at
	// the workspace's root, under a project with notes and a directory on
	// that host) or continues an ended one, on the host it ran on or
	// another that syncs it: host, workspace and project, the model, the
	// permission mode, the prompt. An open session goes on elsewhere or on
	// something else: the hub stops it and starts it again as picked, which
	// the sheet says before its button does it. A dialog over most of the page, the
	// prompt's editor filling it: the longest prompts are written here. For
	// an issue the prompt is written already, to edit. The draft lives on
	// the hub, so closing the dialog loses nothing. Waits for the session to
	// report and opens its page.
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
	import { access } from '#lib/access.svelte.js';
	import { background, Unauthorized } from '#lib/api/client.js';
	import {
		cancelEdit,
		editDraft,
		fetchLaunch,
		fetchPrompts,
		fetchTargets,
		startLaunch,
		type Launch,
		type LaunchTarget
	} from '#lib/api/index.js';
	import type { StartPreset } from '#lib/starter.svelte.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { SmartSelect, type Choice } from '#lib/components/ui/smart-select/index.js';
	import PromptField from '#lib/components/session/PromptField.svelte';
	import { Tray } from '#lib/attachments.svelte.js';
	import {
		clearDraft,
		editHostFor,
		flushDraft,
		initialDraft,
		markSynced,
		noteDraft,
		onHub,
		remoteDraft
	} from '#lib/drafts.js';
	import { fmtBytes, place, plural } from '#lib/format.js';
	import { live } from '#lib/live/store.svelte.js';
	import { fmtPct } from '#lib/machines.js';
	import { customModel, effortChoices, modelChoices } from '#lib/models.js';
	import { issuePrompt } from '#lib/notes.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { wordsOf } from '#lib/review-message.js';
	import { scope } from '#lib/scope.svelte.js';
	import { busy as sessionBusy, isBackground, movingNote } from '#lib/session.js';
	import { starter } from '#lib/starter.svelte.js';

	const MODES: Choice[] = [
		{ value: '', label: 'Default', hint: "The host's own setting" },
		{ value: 'plan', label: 'Plan', hint: 'Reads and plans, changes nothing' },
		{ value: 'acceptEdits', label: 'Accept edits', hint: 'Edits files without asking' }
	];
	/** The project select's value for no project (workspace-wide). */
	const ROOT = '/';
	const POLL_MS = 2000;

	let host = $state('');
	let ws = $state('');
	let project = $state('');
	let model = $state('');
	let mode = $state('');
	let effort = $state('');
	/** A private chat: kept in memory on the hub, deleted at its end. */
	let privateChat = $state(false);
	let text = $state('');
	let field = $state<PromptField | null>(null);
	/** Where sessions can start; null until loaded. */
	let targets = $state<LaunchTarget[] | null>(null);
	let pending = $state<string | null>(null);
	let busy = $state(false);
	let error = $state('');

	const resume = $derived(starter.preset.resume);
	const issue = $derived(starter.preset.issue);
	const draftKey = $derived(
		resume ? `resume:${resume.id}` : issue ? `issue:${issue.slug}` : 'start'
	);
	const draft = $derived(starter.open ? live.drafts.get(draftKey) : undefined);
	const editHost = $derived(editHostFor(host));
	const connected = $derived((targets ?? []).map((t) => t.host));
	/** Where a session to resume can run: connected machines with its workspace. */
	const resumeHosts = $derived(
		resume
			? (targets ?? [])
					.filter((t) => t.workspaces.some((w) => w.name === resume.workspace))
					.map((t) => t.host)
			: []
	);
	/** The picked machine: its workspaces, and what its Claude Code runs. */
	const machine = $derived(targets?.find((t) => t.host === host));
	const workspacesHere = $derived(machine?.workspaces ?? []);
	const models = $derived(machine?.models ?? []);
	const names = $derived(workspacesHere.find((w) => w.name === ws)?.projects);
	/** The picked machine's directory of the workspace, when the hub can tell. */
	const wsDir = $derived(workspacesHere.find((w) => w.name === ws)?.dir ?? null);
	const launch = $derived<Launch | undefined>(pending ? live.launches.get(pending) : undefined);
	/** The open session that is to go on with something changed. */
	const switching = $derived(starter.preset.switching ? resume : undefined);
	const target = $derived(switching ? live.sessions.get(switching.id) : undefined);
	/** Nothing runs it (asleep, or ended meanwhile): there is nothing to stop. */
	const stopped = $derived(
		Boolean(switching) && (!target || target.activity === 'gone' || target.asleep)
	);
	/** A terminal's session leaves for another machine; on its own nothing
	 * can start it in that terminal again. */
	const inTerminal = $derived(Boolean(target) && !stopped && !isBackground(target!));
	const moves = $derived(Boolean(switching) && host !== switching!.host);
	const progress = $derived(target ? movingNote(target) : null);
	/** The files the first prompt carries. */
	const tray = new Tray();
	/** The hub keeps attachments and the picked machine fetches them. NOTE:
	 * a file attached here is no session's yet, so in no workspace: a token
	 * held to some would not see its own file again (`PromptField` says so). */
	const canAttach = $derived(
		Boolean(live.hub?.features.attachments) &&
			Boolean(host) &&
			live.features(host).attachments &&
			access.can('attachments:write') &&
			!access.limited
	);
	/** The hub keeps the draft; else it stays on this device (`onHub`). */
	const draftOnHub = $derived(onHub(draftKey));
	/** Why the draft does not go to an editor: the hub has none of a held
	 * token's start drafts. */
	const editOff = $derived(
		access.can('sessions:reply') && !draftOnHub
			? access.held("open the start sheet's draft in an editor (it is in no workspace)")
			: undefined
	);
	const ready = $derived(
		Boolean(
			access.can('sessions:launch') &&
			host &&
			ws &&
			(resume || project) &&
			(switching
				? moves || ((model || effort || mode) && !inTerminal)
				: text.trim() || (canAttach && tray.ids.length)) &&
			!tray.busy &&
			!busy &&
			!pending &&
			!draft?.editing
		)
	);
	const vimEsc = $derived(prefs.vimOn);

	/** The lists of a session to resume: no pick keeps what it ran on. */
	const kept = (list: Choice[], now?: string | null): Choice[] =>
		resume
			? list.map((c) =>
					c.value
						? c
						: { ...c, label: switching ? 'As it is' : 'As it was', hint: now ?? undefined }
				)
			: list;
	const modelRows = $derived(kept(modelChoices(models), resume?.model));
	const effortRows = $derived(
		kept(effortChoices(models, model || (resume?.model ?? '')), resume?.effort)
	);
	const modeChoices = $derived(
		kept(MODES, MODES.find((m) => m.value === resume?.mode)?.label.toString())
	);

	/** "3 sessions", or nothing for none: a row's figure. */
	const open = (n: number) => (n ? plural(n, 'session') : undefined);
	const running = $derived(live.list.filter((s) => s.activity !== 'gone'));
	const hostChoices = $derived<Choice[]>(
		connected.map((h) => {
			const m = live.hosts.find((x) => x.name === h)?.machine;
			const parts = [
				h === live.here ? 'this device' : null,
				m && m.cpu.usage_pct !== null ? `CPU ${fmtPct(m.cpu.usage_pct)}` : null,
				m?.memory.total ? `mem ${fmtBytes(m.memory.used)} of ${fmtBytes(m.memory.total)}` : null
			];
			return {
				value: h,
				label: h,
				hint: parts.filter(Boolean).join(' · ') || undefined,
				meta: open(running.filter((s) => s.host === h).length)
			};
		})
	);
	const wsChoices = $derived<Choice[]>(
		workspacesHere.map((w) => ({
			value: w.name,
			label: live.wsName(w.name),
			hint: plural(w.projects.length, 'project'),
			meta: open(running.filter((s) => s.workspace === w.name).length)
		}))
	);
	const projectChoices = $derived<Choice[]>([
		...(names ?? []).map((p) => ({
			value: p,
			label: p,
			meta: open(running.filter((s) => s.workspace === ws && s.project === p).length)
		})),
		{
			value: ROOT,
			label: 'Workspace root',
			hint: 'In no single project',
			meta: open(running.filter((s) => s.workspace === ws && !s.project).length)
		}
	]);
	let fieldFocused = $state(false);

	// A fresh sheet: where sessions can start, then the preset, else the
	// last choice and the scope.
	$effect(() => {
		if (!starter.open) return;
		const preset = starter.preset;
		untrack(() => {
			// a session to resume keeps its own options unless one is picked
			model = preset.resume ? '' : prefs.start.model;
			mode = preset.resume ? '' : prefs.start.mode;
			effort = preset.resume ? '' : prefs.start.effort;
			privateChat = false;
			pending = null;
			error = '';
			targets = null;
			fetchTargets()
				.then(({ hosts }) => {
					if (!starter.open) return;
					const starting = hosts.filter((t) => live.features(t.host).launch);
					targets = starting;
					pick(preset, starting);
				})
				.catch((e) => {
					if (e instanceof Unauthorized) live.needToken = true;
					else error = (e as Error).message;
				});
		});
	});

	function pick(preset: StartPreset, hosts: LaunchTarget[]) {
		const r = preset.resume;
		const last = prefs.start.host;
		const has = (h: string | undefined) =>
			hosts.some((t) => t.host === h && (!r || t.workspaces.some((w) => w.name === r.workspace)));
		// NOTE: a terminal's session only moves: another machine is what is picked for it
		const s = preset.switching && r ? live.sessions.get(r.id) : undefined;
		const others = hosts.map((t) => t.host).filter((h) => h !== r?.host && has(h));
		const away = s && !isBackground(s) && !s.asleep ? others[0] : undefined;
		host =
			away ??
			(r && has(r.host) ? r.host : has(last) ? last : hosts.find((t) => has(t.host))?.host) ??
			'';
		const here = hosts.find((t) => t.host === host)?.workspaces ?? [];
		const want = r?.workspace ?? preset.ws ?? scope.current.ws[0] ?? '';
		ws = r?.workspace ?? (here.some((w) => w.name === want) ? want : (here[0]?.name ?? ''));
		const known = here.find((w) => w.name === ws)?.projects ?? [];
		project = r
			? (r.project ?? ROOT)
			: preset.project === null
				? ROOT
				: preset.project && known.includes(preset.project)
					? preset.project
					: '';
	}

	/** Another host: keep the workspace and project where that host has them. */
	function pickHost() {
		const here = workspacesHere;
		if (!here.some((w) => w.name === ws)) ws = here[0]?.name ?? '';
		const known = here.find((w) => w.name === ws)?.projects ?? [];
		if (project !== ROOT && !known.includes(project)) project = '';
	}

	// a level the picked model does not take is let go
	$effect(() => {
		if (effort && !effortRows.some((e) => e.value === effort)) effort = '';
	});

	// the draft of this key, else the issue's prompt
	$effect(() => {
		if (!starter.open) return;
		const key = draftKey;
		const forIssue = issue;
		untrack(() => {
			text = initialDraft(key) || (forIssue ? issuePrompt(forIssue.slug, forIssue.title) : '');
		});
	});

	$effect(() => {
		// NOTE: a private chat's prompt is never kept as a draft on the hub
		if (starter.open && !privateChat) noteDraft(draftKey, text);
	});
	$effect(() => {
		if (privateChat) untrack(() => clearDraft(draftKey));
	});

	// what the hub says (another device, an editor) lands unless typed over
	$effect(() => {
		if (!starter.open) return;
		const adopted = remoteDraft(draftKey);
		if (adopted !== null) text = adopted;
	});

	// The launch moves on through the stream; polled too, for a missed update.
	$effect(() => {
		const id = pending;
		if (!id) return;
		const timer = setInterval(async () => {
			try {
				live.launches.set(id, (await background(() => fetchLaunch(id))).launch);
			} catch (e) {
				if (e instanceof Unauthorized) live.needToken = true;
			}
		}, POLL_MS);
		return () => clearInterval(timer);
	});

	$effect(() => {
		// NOTE: `launch` derives from `pending`: read it before clearing that
		const current = launch;
		if (!current) return;
		if (current.state === 'started') {
			pending = null;
			text = '';
			tray.clear();
			clearDraft(draftKey);
			starter.open = false;
			goto(`/sessions/${current.session}`);
		} else if (current.state === 'failed') {
			pending = null;
			error = current.error;
		}
	});

	async function prompts() {
		return ws ? wordsOf((await fetchPrompts({ workspace: ws, limit: 50 })).items) : [];
	}

	async function start() {
		const body = canAttach ? tray.compose(text) : text.trim();
		if (!ready) return;
		busy = true;
		error = '';
		try {
			const { launch } = await startLaunch({
				host,
				workspace: ws,
				project: project === ROOT ? undefined : project,
				prompt: body,
				model: model || undefined,
				permission_mode: mode || undefined,
				effort: effort || undefined,
				resume: resume?.id,
				restart: switching ? true : undefined,
				issue: issue?.slug,
				private: privateChat && !resume && !issue ? true : undefined
			});
			if (!resume) prefs.setStart({ host, model, mode, effort });
			field?.remember(body);
			// NOTE: the stream may have moved the launch on before this answer came
			if (!live.launches.has(launch.id)) live.launches.set(launch.id, launch);
			pending = launch.id;
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	async function edit() {
		if (!editHost || !draftOnHub) return;
		error = '';
		try {
			// NOTE: a write still on its way would be refused once the editor has it
			await flushDraft(draftKey);
			const sent = text;
			const { draft } = await editDraft(draftKey, editHost, sent);
			markSynced(draftKey, sent);
			live.putDraft(draft);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	async function cancel() {
		error = '';
		try {
			live.putDraft((await cancelEdit(draftKey)).draft);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		}
	}

	const choiceClass = 'flex min-w-0 flex-col gap-1 text-xs text-muted-foreground';
</script>

<Dialog.Root bind:open={starter.open}>
	<Dialog.Content
		class="flex h-[min(92dvh,70rem)] w-[min(96vw,80rem)] max-w-none flex-col gap-3 p-4 max-sm:h-dvh max-sm:w-screen max-sm:max-w-none max-sm:rounded-none sm:max-w-none"
		escapeKeydownBehavior={vimEsc && fieldFocused ? 'ignore' : 'close'}
	>
		<Dialog.Header class="gap-1 pr-8">
			<Dialog.Title
				>{switching
					? 'Move or switch the session'
					: resume
						? 'Resume the session'
						: issue
							? 'Work on this issue'
							: 'Start a session'}</Dialog.Title
			>
			<Dialog.Description>
				{#if issue}
					Starts a session on “{issue.title}”. It claims the issue when it reports, so the board
					shows it in progress.
				{:else if switching}
					“{switching.title}” is stopped and goes on where and as you pick: the same session, its
					conversation and its title. What you do not pick stays.
				{:else if resume}
					Resumes “{resume.title}” in the background on {host || resume.host}, in
					{place(resume.cwd)}: its conversation goes on from where it stopped.
				{:else}
					Runs <code class="font-mono">claude --bg</code> on the host at the workspace's root{#if wsDir}
						, <code class="font-mono">{wsDir}</code>{/if} (its harness and direnv), placed under the project.
					Its questions and approvals reach this device; the draft stays
					{draftOnHub ? 'on the hub' : 'on this device'} until the session starts.
				{/if}
			</Dialog.Description>
		</Dialog.Header>

		{#if !targets}
			<p class="text-sm text-muted-foreground">Loading…</p>
		{:else if !connected.length}
			<p class="text-sm text-muted-foreground">
				No connected machine starts sessions: they start on a workstation whose ccdash collector is
				up, with <code class="font-mono">[launch] command</code> set.
			</p>
		{:else}
			<div class="flex flex-wrap items-end gap-2">
				{#if !resume}
					<div class="{choiceClass} w-36">
						Host
						<SmartSelect label="Host" bind:value={host} options={hostChoices} onchange={pickHost} />
					</div>
					<div class="{choiceClass} w-40">
						Workspace
						<SmartSelect
							label="Workspace"
							bind:value={ws}
							options={wsChoices}
							onchange={() => (project = '')}
						/>
					</div>
					<div class="{choiceClass} min-w-56 flex-1">
						Project
						<SmartSelect
							label="Project"
							bind:value={project}
							options={projectChoices}
							placeholder={names?.length ? 'Pick a project' : 'No project here'}
							searchPlaceholder="Filter projects"
						/>
					</div>
				{:else}
					<div class="{choiceClass} w-full sm:w-auto sm:flex-1" role="group" aria-label="Machine">
						Machine
						<div class="flex flex-wrap gap-1.5">
							{#each resumeHosts as h (h)}
								<Button
									variant={host === h ? 'default' : 'outline'}
									size="sm"
									aria-pressed={host === h}
									disabled={inTerminal && h === resume.host}
									title={inTerminal && h === resume.host
										? 'It runs in a terminal there: change its model in that terminal'
										: undefined}
									onclick={() => (host = h)}
									>{h}{#if h === resume.host}<span class="opacity-70"
											>· {switching && !stopped ? 'runs here' : 'last ran here'}</span
										>{/if}</Button
								>
							{/each}
							{#if !connected.includes(resume.host)}
								<Button variant="outline" size="sm" disabled title="Its collector is not connected"
									>{resume.host} <span class="opacity-70">· offline</span></Button
								>
							{/if}
						</div>
					</div>
				{/if}
				<div class="{choiceClass} w-36">
					Model
					<SmartSelect
						label="Model"
						bind:value={model}
						options={modelRows}
						custom={customModel}
						searchPlaceholder="Opus, 4.8, a full name…"
					/>
				</div>
				<div class="{choiceClass} w-32">
					Effort
					<SmartSelect label="Effort" bind:value={effort} options={effortRows} />
				</div>
				<div class="{choiceClass} w-36">
					Permission mode
					<SmartSelect label="Permission mode" bind:value={mode} options={modeChoices} />
				</div>
			</div>
			{#if !switching && !resume && !issue}
				<label class="flex items-start gap-2 text-sm" data-testid="private-chat">
					<Switch bind:checked={privateChat} aria-label="Private chat" class="mt-0.5" />
					<span class="flex flex-col gap-0.5">
						<span class="font-medium">Private chat</span>
						{#if privateChat}
							<span class="text-xs text-muted-foreground">
								Nothing of it is kept. The hub holds it in memory while it runs; when it ends, its
								conversation, prompts and files are deleted from the hub and from the machine it
								runs on, with only its cost and tokens counted. Not deleted: the files it changes,
								Claude Code's own counters in <code class="font-mono">~/.claude.json</code>, and
								what Anthropic keeps under your account's terms. It writes no notes and cannot be
								continued.
							</span>
						{/if}
					</span>
				</label>
			{/if}
			{#if switching}
				{#if pending}
					<p class="rounded-lg border bg-muted/40 px-3 py-2 text-xs" role="status">
						{progress ?? `Starting on ${host}`}; the session's page opens when it reports.
					</p>
				{:else if inTerminal && resumeHosts.every((h) => h === switching.host)}
					<p class="text-xs text-critical">
						No other connected machine has the workspace {live.wsName(switching.workspace ?? '')},
						and a terminal's session changes its model in that terminal.
					</p>
				{:else if stopped}
					<p class="text-xs text-muted-foreground" data-slot="switch-warning">
						No process runs it now.
						{#if moves}
							{host} gets its conversation and its files from the hub{connected.includes(
								switching.host
							)
								? ''
								: `; what ${switching.host} had not sent before it went offline stays there`}.
						{/if}
						Without a prompt it waits for one.
					</p>
				{:else}
					<p
						class="rounded-lg border px-3 py-2 text-xs {target && sessionBusy(target)
							? 'border-warning/50 bg-warning/10'
							: 'bg-muted/40'}"
						data-slot="switch-warning"
					>
						{#if target && sessionBusy(target)}
							<strong class="font-medium"
								>It is working now: the turn in progress is cut off.</strong
							>
						{/if}
						{#if inTerminal}
							Claude in the terminal on {switching.host} is closed, and the session goes on in the background
							on {host}, where <em>Open</em> brings it into a terminal.
						{:else}
							Its process on {switching.host} is stopped and started again{moves
								? ` on ${host}`
								: ''}, in the background.
						{/if}
						{#if moves}
							The conversation and the changed files travel first, which can take some seconds.
						{/if}
						Without a prompt it waits for one.
					</p>
				{/if}
			{:else if resume}
				{#if !resumeHosts.length}
					<p class="text-xs text-critical">
						No connected machine has the workspace {live.wsName(resume.workspace ?? '')}.
					</p>
				{:else if host && host !== resume.host}
					<p class="text-xs text-muted-foreground">
						It last ran on {resume.host}; {host} fetches its transcript from the hub first, then goes
						on with it.
					</p>
				{/if}
			{/if}
			<div
				class="flex min-h-0 flex-1 flex-col"
				onfocusin={() => (fieldFocused = true)}
				onfocusout={() => (fieldFocused = false)}
			>
				<PromptField
					bind:this={field}
					bind:text
					{prompts}
					historyNote="The workspace's prompts."
					{host}
					workspace={ws || null}
					continues={resume?.id}
					placeholder={switching
						? 'What should it do next? (optional)'
						: resume
							? 'What next?'
							: 'What should Claude do?'}
					label="Prompt"
					rows={6}
					fill
					disabled={busy || Boolean(pending)}
					editing={draft?.editing ?? null}
					tray={canAttach ? tray : null}
					{editHost}
					{editOff}
					notice={draft?.notice ?? null}
					onsubmit={start}
					onedit={edit}
					oncanceledit={cancel}
					onsave={() => flushDraft(draftKey)}
				>
					{#snippet actions()}
						<Button
							type="submit"
							size="sm"
							variant={target && !stopped && sessionBusy(target) ? 'destructive' : 'default'}
							disabled={!ready}
							needs="sessions:launch"
							title="Ctrl Enter"
						>
							{#if busy || pending}<LoaderCircleIcon class="animate-spin" />{/if}
							{switching ? (moves ? `Move to ${host}` : 'Switch') : resume ? 'Resume' : 'Start'}
						</Button>
					{/snippet}
				</PromptField>
			</div>
			{#if pending && !switching}
				<p class="text-xs text-muted-foreground" role="status">
					Starting on {host}; the session's page opens when it reports.
				</p>
			{/if}
		{/if}
		{#if error}<p class="text-xs text-critical" role="alert">{error}</p>{/if}
	</Dialog.Content>
</Dialog.Root>
