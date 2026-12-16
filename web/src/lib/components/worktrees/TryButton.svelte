<script lang="ts">
	// "Try it here" and "Put it back" for one worktree: its changes go
	// into the repository's base checkout on its machine as uncommitted
	// changes that follow it (where the dev server runs with its data),
	// and out again. What the machine said is handed to the place that
	// shows it; the list of worktrees follows by itself.
	import { ApiError, Unauthorized } from '#lib/api/client.js';
	import { putBackWorktree, tryWorktree } from '#lib/api/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { repoOf, tryable, type Copy } from '#lib/worktrees.js';

	let {
		w,
		size = 'sm',
		onsaid
	}: {
		w: Copy;
		size?: 'xs' | 'sm';
		/** What the machine answered, or why it refused. */
		onsaid: (message: string, refused: boolean) => void;
	} = $props();

	let busy = $state(false);
	const repo = $derived(repoOf(w)?.split('/').pop() ?? 'the repository');
	const on = $derived(live.connected(w.host));

	async function ask(what: 'try' | 'back') {
		busy = true;
		try {
			const call = what === 'try' ? tryWorktree : putBackWorktree;
			onsaid((await call(w.host, w.path)).message, false);
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			onsaid(e instanceof ApiError || e instanceof Error ? e.message : String(e), true);
		} finally {
			busy = false;
		}
	}
</script>

{#if w.tried}
	<Button
		variant="outline"
		{size}
		disabled={busy || !on}
		needs="worktrees:manage"
		data-testid="worktree-back"
		title="Takes its files out of {repo} again; a file you changed there since is left as it is"
		onclick={() => ask('back')}>{busy ? 'Putting it back…' : 'Put it back'}</Button
	>
{:else if tryable(w)}
	<Button
		variant="outline"
		{size}
		disabled={busy || !on}
		needs="worktrees:manage"
		data-testid="worktree-try"
		title="Puts its changes into {repo} on {w.host} as uncommitted changes that follow it, for the dev server there; never over changes {repo} has of its own"
		onclick={() => ask('try')}>{busy ? 'Trying it…' : 'Try it here'}</Button
	>
{/if}
