<script lang="ts">
	// Where a remark on some lines is written, under them: the chat's own
	// field, small. It grows with the text, takes pictures, completes paths,
	// has vim keys where they are on, and expands to the whole composer.
	import { onDestroy, onMount } from 'svelte';
	import { access } from '#lib/access.svelte.js';
	import { compose, parse, Tray } from '#lib/attachments.svelte.js';
	import PromptField from '#lib/components/session/PromptField.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { live } from '#lib/live/store.svelte.js';
	import { remarkField } from './field.js';

	let {
		text = '',
		about,
		onsay,
		oncancel,
		onnote
	}: {
		text?: string;
		/** What it is about, in the field while it is empty. */
		about: string;
		onsay: (text: string) => void;
		oncancel: () => void;
		/** The words so far, a moment after each change. */
		onnote?: (text: string) => void;
	} = $props();

	const NOTE_MS = 400;
	const at = remarkField();
	// svelte-ignore state_referenced_locally
	const had = parse(text);
	let value = $state(had.text);
	const tray = new Tray(at?.session?.id, undefined, had.ids);
	const canAttach = $derived(
		Boolean(at?.session && live.hub?.features.attachments) &&
			live.features(at!.host).attachments &&
			access.can('attachments:write')
	);
	const whole = $derived(compose(value, tray.ids));
	let field = $state<PromptField | null>(null);
	onMount(() => field?.focus());

	const say = () => {
		if (tray.busy) return;
		if (whole) onsay(whole);
		else oncancel();
	};
	let timer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		const now = whole;
		clearTimeout(timer);
		timer = setTimeout(() => onnote?.(now), NOTE_MS);
	});
	onDestroy(() => clearTimeout(timer));
</script>

<div class="soft-in font-sans shadow-sm" data-testid="remark-box">
	<PromptField
		bind:this={field}
		bind:text={value}
		plain
		slim
		session={at?.session?.id}
		host={at?.host}
		workspace={at?.session?.workspace ?? null}
		placeholder={about}
		label={about}
		tray={canAttach ? tray : null}
		onsubmit={say}
		onleave={() => !whole && oncancel()}
	>
		{#snippet actions()}
			<Button type="button" variant="ghost" size="xs" onclick={oncancel}>Cancel</Button>
			<Button
				type="button"
				size="xs"
				disabled={!whole || tray.busy}
				title={tray.busy ? 'Waiting for the upload' : 'Ctrl Enter'}
				onclick={say}>{text && !onnote ? 'Change it' : 'Add'}</Button
			>
		{/snippet}
	</PromptField>
</div>
