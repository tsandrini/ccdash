<script lang="ts">
	// Projects › New project: a directory with an empty git repository on
	// one machine (the workspace sync carries it to the others), private
	// from the start when asked.
	import { goto } from '$app/navigation';
	import { Unauthorized } from '#lib/api/client.js';
	import { createProject, fetchTargets, type LaunchTarget } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { SmartSelect } from '#lib/components/ui/smart-select/index.js';
	import { Switch } from '#lib/components/ui/switch/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { projectHref } from '#lib/notes.js';
	import { privacy } from '#lib/private.svelte.js';

	let { open = $bindable(false), workspace = '' }: { open?: boolean; workspace?: string } =
		$props();

	let targets = $state<LaunchTarget[] | null>(null);
	let ws = $state('');
	let host = $state('');
	let name = $state('');
	let makePrivate = $state(false);
	let busy = $state(false);
	let error = $state('');

	/** One plain directory name, as the hub takes it. */
	const NAME = /^[A-Za-z0-9_][A-Za-z0-9._-]{0,99}$/;

	$effect(() => {
		if (!open) return;
		ws = workspace;
		name = '';
		makePrivate = false;
		error = '';
		targets = null;
		fetchTargets()
			.then(({ hosts }) => {
				targets = hosts;
				ws ||= hosts.flatMap((h) => h.workspaces.map((w) => w.name))[0] ?? '';
				pickHost();
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else error = (e as Error).message;
			});
	});

	const workspaces = $derived(
		[...new Set((targets ?? []).flatMap((t) => t.workspaces.map((w) => w.name)))].map((w) => ({
			value: w,
			label: w
		}))
	);
	const hosts = $derived(
		(targets ?? [])
			.filter((t) => t.workspaces.some((w) => w.name === ws))
			.map((t) => ({
				value: t.host,
				label: t.host,
				hint: t.workspaces.find((w) => w.name === ws)?.dir ?? undefined
			}))
	);
	const taken = $derived(
		(targets ?? []).some((t) =>
			t.workspaces.some((w) => w.name === ws && w.projects.includes(name.trim()))
		)
	);
	const valid = $derived(NAME.test(name.trim()) && !taken);
	const where = $derived(hosts.find((h) => h.value === host)?.hint);

	function pickHost() {
		if (hosts.some((h) => h.value === host)) return;
		host = hosts.find((h) => h.value === live.here)?.value ?? hosts[0]?.value ?? '';
	}

	async function create() {
		if (!valid || !ws || !host) return;
		busy = true;
		error = '';
		const project = name.trim();
		try {
			await createProject({
				workspace: ws,
				name: project,
				host,
				private: makePrivate || undefined
			});
			open = false;
			if (makePrivate && !privacy.shown) {
				await privacy.load();
				await goto('/projects');
			} else {
				await goto(projectHref(ws, project));
			}
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="sm:max-w-lg" data-testid="new-project">
		<Dialog.Header>
			<Dialog.Title>New project</Dialog.Title>
			<Dialog.Description>
				A directory in the workspace with an empty git repository (<code class="font-mono"
					>git init</code
				>, no commit). With the workspace sync on, it reaches the other machines by itself.
			</Dialog.Description>
		</Dialog.Header>
		<form
			class="flex flex-col gap-3"
			onsubmit={(e) => {
				e.preventDefault();
				void create();
			}}
		>
			<div class="grid grid-cols-2 gap-3">
				<label class="flex flex-col gap-1 text-sm">
					Workspace
					<SmartSelect
						label="Workspace"
						bind:value={ws}
						options={workspaces}
						onchange={pickHost}
						disabled={!targets}
					/>
				</label>
				<label class="flex flex-col gap-1 text-sm">
					Machine
					<SmartSelect label="Machine" bind:value={host} options={hosts} disabled={!targets} />
				</label>
			</div>
			<label class="flex flex-col gap-1 text-sm">
				Name
				<Input bind:value={name} placeholder="my-project" autocomplete="off" spellcheck={false} />
				<span class="text-xs text-muted-foreground">
					{#if taken}
						<span class="text-destructive">{ws} has a project {name.trim()} already.</span>
					{:else if name && !NAME.test(name.trim())}
						<span class="text-destructive"
							>Letters, digits, '.', '_' and '-', not starting with '.' or '-'.</span
						>
					{:else if where && name}
						{where}/{name.trim()}
					{:else}
						One directory name.
					{/if}
				</span>
			</label>
			<label class="flex items-start gap-2 text-sm">
				<Switch bind:checked={makePrivate} aria-label="Private project" class="mt-0.5" />
				<span class="flex flex-col gap-0.5">
					<span class="font-medium">Private</span>
					<span class="text-xs text-muted-foreground">
						Marked private before the directory exists: other projects' sessions never see it{privacy.shown
							? '.'
							: ', and this device shows it only after Shift P.'}
					</span>
				</span>
			</label>
			{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
			<Dialog.Footer>
				<Button variant="outline" type="button" onclick={() => (open = false)}>Cancel</Button>
				<Button type="submit" disabled={!valid || !host || busy} needs="projects:manage"
					>Make it</Button
				>
			</Dialog.Footer>
		</form>
	</Dialog.Content>
</Dialog.Root>
