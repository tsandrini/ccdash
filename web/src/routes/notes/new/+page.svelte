<script lang="ts">
	// A new note: `?ws=&kind=&project=` preselect where it goes.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import type { NoteKind } from '#lib/api/types.js';
	import NoteEditor from '#lib/components/notes/NoteEditor.svelte';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import { live } from '#lib/live/store.svelte.js';
	import { KIND_LABEL, KINDS, noteHref, projectHref } from '#lib/notes.js';
	import { scope } from '#lib/scope.svelte.js';

	const q = $derived(page.url.searchParams);
	const ws = $derived(q.get('ws') || scope.current.ws[0] || live.workspaces[0] || '');
	// NOTE: a report is published from a file, never written here
	const kind = $derived(
		(KINDS.find((k) => k === q.get('kind') && k !== 'report' && k !== 'progress') ??
			'memory') as Exclude<NoteKind, 'progress' | 'report'>
	);
	const project = $derived(q.get('project'));
</script>

<svelte:head>
	<title>New {KIND_LABEL[kind].toLowerCase()} · ccdash</title>
</svelte:head>

<div class="mx-auto flex max-w-3xl flex-col gap-3 p-3 sm:p-4">
	<PageHead
		title="New {KIND_LABEL[kind].toLowerCase()}"
		crumbs={[
			{ label: 'Projects', href: '/projects' },
			...(ws ? [{ label: live.wsName(ws), href: projectHref(ws) }] : [])
		]}
		scoped={false}
	/>
	{#if ws}
		{#key `${ws}/${kind}/${project}`}
			<NoteEditor
				{ws}
				{kind}
				{project}
				onsaved={(note) => goto(noteHref(note.workspace, note.slug))}
				oncancel={() => history.back()}
			/>
		{/key}
	{:else}
		<p class="text-sm text-muted-foreground">Waiting for the hub's workspaces…</p>
	{/if}
</div>
