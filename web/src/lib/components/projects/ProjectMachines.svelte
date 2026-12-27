<script lang="ts">
	// The machines a project is on, in its Settings: what each has in its
	// place, asked now, and how its files get there.
	import { Unauthorized } from '#lib/api/client.js';
	import { checkProject } from '#lib/api/index.js';
	import type { ProjectCheck } from '#lib/api/types.js';
	import { access, needs } from '#lib/access.svelte.js';
	import { live } from '#lib/live/store.svelte.js';
	import { filesLabel, filesText, machinesText } from '#lib/machine-files.js';
	import { projectLine } from '#lib/project-machines.js';

	let { ws, project }: { ws: string; project: string } = $props();

	let check = $state<ProjectCheck | null>(null);
	let error = $state('');

	$effect(() => {
		const [w, p] = [ws, project];
		check = null;
		error = '';
		if (!access.can('projects:manage')) return;
		checkProject(w, p)
			.then((found) => {
				if (w === ws && p === project) check = found;
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else error = (e as Error).message;
			});
	});

	const files = $derived(filesText(check?.machines ?? [], 'project'));
</script>

<div class="flex flex-col text-sm" data-testid="project-machines">
	{#if !access.can('projects:manage')}
		<p class="py-1 text-muted-foreground" {...needs('projects:manage')}>
			A key that manages projects sees them here.
		</p>
	{:else if error}
		<p class="py-1 text-destructive" role="alert">{error}</p>
	{:else if !check}
		<p class="py-1 text-muted-foreground">Asking the machines…</p>
	{:else}
		{#if files}<p class="pb-1 text-xs text-muted-foreground">{files}</p>{/if}
		<ul class="divide-y">
			{#each check.machines as m (m.host)}
				{@const line = projectLine(m)}
				{@const label = filesLabel(m)}
				<li
					class="grid grid-cols-1 gap-x-3 py-2 sm:grid-cols-[8rem_minmax(0,1fr)]"
					data-testid="project-on-{m.host}"
				>
					<span class="flex min-w-0 items-baseline gap-2">
						<a
							class="truncate font-medium hover:underline"
							href="/machines/{encodeURIComponent(m.host)}">{m.host}</a
						>
						{#if label}
							<span class="text-[11px] text-muted-foreground" title={label.why}>{label.text}</span>
						{/if}
					</span>
					<span class="flex min-w-0 flex-col">
						<span
							class="truncate font-mono text-xs {m.state === 'there'
								? ''
								: 'text-muted-foreground'}"
							title={m.path}>{m.path}</span
						>
						<span
							class="text-xs {line.tone === 'wrong' ? 'text-destructive' : 'text-muted-foreground'}"
							>{line.text}</span
						>
					</span>
				</li>
			{/each}
		</ul>
		{#if check.without.length}
			<p class="border-t pt-2 text-xs text-muted-foreground">
				{live.wsName(ws)} is not on {machinesText(check.without)}.
			</p>
		{/if}
	{/if}
</div>
