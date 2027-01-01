<script lang="ts">
	// The side pane's frame: its tabs (one per kind in the registry), the
	// close button and the shown tab. The session's page puts it in a column
	// next to the chat, or in a sheet over it on a narrow screen.
	import XIcon from '@lucide/svelte/icons/x';
	import type { Session } from '#lib/api/types.js';
	import ResizeHandle from '#lib/components/app/ResizeHandle.svelte';
	import { Button } from '#lib/components/ui/button/index.js';
	import { PANE_TABS, pane } from '#lib/pane.svelte.js';
	import { shell } from '#lib/shell.svelte.js';
	import { cn } from '#lib/utils.js';

	let {
		session: s,
		aside,
		class: className = ''
	}: {
		session: Session;
		/** Where it is, when it shares the page with the chat; else it is a sheet. */
		aside?: 'right' | 'bottom';
		class?: string;
	} = $props();

	const state = $derived(pane.of(s.id));
	const tab = $derived(PANE_TABS.find((t) => t.id === state.tab) ?? PANE_TABS[0]);
</script>

<aside
	class={cn('relative flex h-full min-w-0 flex-col bg-background', className)}
	aria-label="Side pane"
	data-testid="side-pane"
>
	<div class="flex items-center gap-1 border-b px-2 py-1.5">
		<div class="flex min-w-0 flex-1 items-center gap-1" role="tablist" aria-label="Side pane">
			{#each PANE_TABS as t (t.id)}
				<button
					type="button"
					role="tab"
					aria-selected={t.id === tab.id}
					class={cn(
						'inline-flex items-center gap-1.5 rounded-md px-2 py-1 text-sm',
						t.id === tab.id
							? 'bg-sidebar-accent font-medium'
							: 'text-muted-foreground hover:bg-accent/40'
					)}
					onclick={() => pane.show(s.id, t.id)}
				>
					<t.icon class="size-4 shrink-0" aria-hidden="true" />
					{t.label}
				</button>
			{/each}
		</div>
		<Button
			variant="ghost"
			size="icon-sm"
			aria-label="Close the side pane"
			title="Close"
			onclick={() => pane.close(s.id)}
		>
			<XIcon />
		</Button>
	</div>
	<div class="min-h-0 flex-1 overflow-y-auto p-3">
		<tab.component
			session={s}
			target={state.target}
			ontarget={(target) => pane.show(s.id, tab.id, target)}
		/>
	</div>
	{#if aside === 'right'}
		<ResizeHandle
			name={shell.sized('session-side')}
			label="The side pane"
			edge="left"
			min={20}
			keep={24}
		/>
	{:else if aside === 'bottom'}
		<ResizeHandle
			name={shell.sized('session-under')}
			label="The side pane"
			edge="top"
			min={10}
			keep={20}
		/>
	{/if}
</aside>
