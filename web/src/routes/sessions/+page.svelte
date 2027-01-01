<script lang="ts">
	// The sessions: a phone has the list here that the pane has on a larger
	// screen. Beside the pane there is nothing to add to it, so the page
	// leads on to a chat: the one looked at last, else the newest. While
	// there is none at all, a large plus stands here.
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { Unauthorized } from '#lib/api/client.js';
	import { fetchPast } from '#lib/api/index.js';
	import FirstSession from '#lib/components/app/FirstSession.svelte';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import SideList from '#lib/components/shell/side/SideList.svelte';
	import { lastChat } from '#lib/last-chat.js';
	import { live } from '#lib/live/store.svelte.js';
	import { scope } from '#lib/scope.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { openRows } from '#lib/side-rows.js';

	/** There is no session to lead to. */
	let none = $state(false);
	/** Why the earlier ones could not be asked for. */
	let error = $state('');

	/** What tells that there may be another answer. NOTE: as text: the scope
	 * is a new object with every word from a machine. */
	const asked = $derived(JSON.stringify([scope.current, live.list.length]));

	/** The chat to open; null when the hub has none in what is picked. */
	async function chat(): Promise<string | null> {
		const last = lastChat();
		const { ws, hosts } = scope.current;
		if (
			last &&
			(!ws.length || ws.includes(last.workspace ?? '')) &&
			(!hosts.length || hosts.includes(last.host))
		)
			return last.id;
		const [newest] = openRows(
			live.list.filter((s) => scope.covers(s)),
			() => true
		).sort((a, b) => b.touched - a.touched);
		if (newest) return newest.id;
		const past = await fetchPast({
			limit: 1,
			own: 'true',
			order_by: 'prompted',
			...scope.params()
		});
		return past.items[0]?.id ?? null;
	}

	$effect(() => {
		void asked;
		const stay = shell.phone;
		if (!live.ready) return;
		let left = false;
		untrack(chat)
			.then((id) => {
				if (left) return;
				none = id === null;
				error = '';
				if (id && !stay) void goto(`/sessions/${id}`, { replace: true });
			})
			.catch((e) => {
				if (e instanceof Unauthorized) live.needToken = true;
				else if (!left && !stay) error = (e as Error).message;
			});
		return () => (left = true);
	});
</script>

<PageHead title="Sessions" />
{#if none}
	<FirstSession />
{:else if error}
	<p class="p-4 text-sm text-critical" role="alert">The sessions could not be read: {error}</p>
{:else if shell.phone}
	<div class="@container/pane flex h-full flex-col bg-sidebar pt-1.5 text-sidebar-foreground">
		<SideList page />
	</div>
{/if}
