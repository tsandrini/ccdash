<script lang="ts">
	// Opens the start sheet for a session on an open issue, in the issue's
	// workspace and project. `onstart` closes what the sheet would cover.
	import PlayIcon from '@lucide/svelte/icons/play';
	import { Button } from '#lib/components/ui/button/index.js';
	import { noHost, workOn } from '#lib/issue-menu.js';

	let {
		ws,
		issue,
		size = 'xs',
		onstart
	}: {
		ws: string;
		issue: { slug: string; title: string; project: string | null };
		size?: 'xs' | 'sm';
		onstart?: () => void;
	} = $props();

	const none = $derived(noHost());
</script>

<Button
	variant="outline"
	{size}
	disabled={Boolean(none)}
	needs="sessions:launch"
	title={none ?? 'Start a session on this issue'}
	onclick={() => {
		onstart?.();
		workOn(ws, issue);
	}}
>
	<PlayIcon /> Work on this
</Button>
