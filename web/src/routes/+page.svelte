<script lang="ts">
	// Now: how things stand and what to do about it.
	import MessageSquarePlusIcon from '@lucide/svelte/icons/message-square-plus';
	import { access } from '#lib/access.svelte.js';
	import Now from '#lib/components/now/Now.svelte';
	import PageHead from '#lib/components/shell/PageHead.svelte';
	import { noHost } from '#lib/issue-menu.js';
	import { starter } from '#lib/starter.svelte.js';
</script>

<PageHead
	title="Now"
	actions={() => [
		[
			{
				id: 'new',
				label: 'New session…',
				icon: MessageSquarePlusIcon,
				why: access.why('sessions:launch') ?? noHost(),
				run: () => starter.show()
			}
		]
	]}
/>
<Now />
