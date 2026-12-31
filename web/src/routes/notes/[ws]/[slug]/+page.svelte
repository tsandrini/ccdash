<script lang="ts">
	// A note as a page; `?edit=1` opens the editor.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import NoteView from '#lib/components/notes/NoteView.svelte';
	import { noteHref, projectHref } from '#lib/notes.js';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import { live } from '#lib/live/store.svelte.js';

	const ws = $derived(page.params.ws!);
	const slug = $derived(page.params.slug!);
	const edit = $derived(page.url.searchParams.get('edit') === '1');
	let title = $state('');
	let note = $state<NoteView>();
</script>

<svelte:head>
	<title>{title || 'Note'} · ccdash</title>
</svelte:head>

<div class="mx-auto flex max-w-3xl flex-col gap-3 p-3 sm:p-4">
	<PageHead
		title={title || 'Note'}
		crumbs={[
			{ label: 'Projects', href: '/projects' },
			{ label: live.wsName(ws), href: projectHref(ws) }
		]}
		actions={() => note?.items() ?? []}
		scoped={false}
	/>
	<NoteView
		bare
		bind:this={note}
		{ws}
		{slug}
		{edit}
		onnavigate={(w, s) => goto(noteHref(w, s))}
		ontitle={(t) => (title = t)}
	/>
</div>
