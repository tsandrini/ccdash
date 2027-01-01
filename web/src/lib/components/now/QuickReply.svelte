<script lang="ts">
	// An answer to a session from a card: the quick replies as chips, and a
	// field that grows. It is the same draft as in the session's own message
	// box. With the channel it starts a turn; without, it waits for the next
	// prompt.
	import SendIcon from '@lucide/svelte/icons/send-horizontal';
	import { access, needs } from '#lib/access.svelte.js';
	import { Unauthorized } from '#lib/api/client.js';
	import { messageTo, replyTo } from '#lib/api/index.js';
	import type { Session } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Textarea } from '#lib/components/ui/textarea/index.js';
	import { clearDraft, initialDraft, noteDraft, remoteDraft, sessionDraft } from '#lib/drafts.js';
	import { live } from '#lib/live/store.svelte.js';
	import { prefs } from '#lib/prefs.svelte.js';
	import { label } from '#lib/session.js';
	import { told } from '#lib/told.svelte.js';

	let { session: s }: { session: Session } = $props();

	// svelte-ignore state_referenced_locally
	const key = sessionDraft(s.id);
	let text = $state(initialDraft(key));
	let busy = $state(false);
	let error = $state('');
	/** In the field of a token that may not reply: a card's field is narrow. */
	const off = $derived(
		access.can('sessions:reply')
			? undefined
			: access.me
				? 'Missing sessions:reply'
				: access.why('sessions:reply')
	);

	$effect(() => {
		const adopted = remoteDraft(key);
		if (adopted !== null) text = adopted;
	});

	/** Sends `value`; a chip's words leave what was typed where it is. */
	async function send(value: string, typed: boolean) {
		const body = value.trim();
		if (!body || busy || !access.can('sessions:reply')) return;
		busy = true;
		error = '';
		try {
			if (s.channel) live.put((await replyTo(s.id, body)).session);
			else {
				await messageTo(s.id, body);
				told.say(`${label(s)} gets it with its next prompt.`);
			}
			if (typed) {
				text = '';
				clearDraft(key);
			}
		} catch (e) {
			if (e instanceof Unauthorized) live.needToken = true;
			else error = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<form
	class="flex flex-col gap-2"
	onsubmit={(e) => {
		e.preventDefault();
		void send(text, true);
	}}
>
	<div class="flex items-end gap-1.5">
		<Textarea
			bind:value={text}
			rows={1}
			oninput={() => noteDraft(key, text)}
			onkeydown={(e) => {
				if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
					e.preventDefault();
					void send(text, true);
				}
			}}
			placeholder={off ?? (s.channel ? 'Reply…' : 'For its next prompt…')}
			aria-label="Reply to {label(s)}"
			disabled={busy}
			class="max-h-40 min-h-8 resize-none py-1.5 text-sm"
			{...needs('sessions:reply')}
		/>
		<Button
			type="submit"
			size="icon"
			disabled={busy || !text.trim()}
			needs="sessions:reply"
			aria-label="Send"
			title={s.channel ? 'Send (Ctrl Enter)' : 'Leave it for the next prompt (Ctrl Enter)'}
			><SendIcon /></Button
		>
	</div>
	{#if prefs.quick.length}
		<div class="flex flex-wrap gap-1.5">
			{#each prefs.quick as q (q)}
				<Button
					variant="outline"
					size="xs"
					class="max-w-full pointer-coarse:h-8"
					disabled={busy}
					needs="sessions:reply"
					onclick={() => send(q, false)}><span class="truncate">{q}</span></Button
				>
			{/each}
		</div>
	{/if}
	{#if error}<p class="text-xs text-critical" role="alert">{error}</p>{/if}
</form>
