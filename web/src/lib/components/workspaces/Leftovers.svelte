<script lang="ts">
	// The directories a deletion leaves on the machines, each to be cleaned
	// up by hand: ccdash deletes no workspace's directory.
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import FolderIcon from '@lucide/svelte/icons/folder';
	import type { WorkspaceMachine } from '#lib/api/types.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { copyText } from '#lib/utils.js';
	import { factsText } from '#lib/workspace-registry.js';

	let { machines, done = false }: { machines: WorkspaceMachine[]; done?: boolean } = $props();

	let copied = $state('');
	async function copy(p: WorkspaceMachine) {
		if (p.path && (await copyText(p.path))) copied = `${p.host} ${p.path}`;
	}
</script>

{#if machines.length}
	<section
		class="flex flex-col gap-2 rounded-lg border border-warning/60 bg-warning/10 p-3 text-sm"
		data-testid="workspace-leftovers"
	>
		<div class="flex flex-col gap-0.5">
			<h3 class="font-semibold">
				{done ? 'Left for you to clean up' : 'Your files stay, for you to clean up'}
			</h3>
			<p class="text-xs text-muted-foreground">
				{done
					? 'These directories are still on your machines. Delete them yourself if you no longer need them.'
					: 'ccdash deletes no directory of a workspace. Afterwards these are still there, and it no longer lists them.'}
			</p>
		</div>
		<ul class="divide-y divide-warning/30">
			{#each machines as p (p.host)}
				<li class="flex items-center gap-2.5 py-1.5">
					<FolderIcon class="size-4 shrink-0 text-muted-foreground" />
					<span class="flex min-w-0 flex-1 flex-col">
						<span class="font-mono text-xs break-all">{p.path}</span>
						<span class="text-xs text-muted-foreground">
							<span class="font-medium text-foreground">{p.host}</span>:
							{p.facts
								? factsText(p.facts)
								: `${p.connected ? (p.problem ?? 'not asked') : 'not connected'}, so not looked at`}
						</span>
					</span>
					{#if done}
						<Button variant="outline" size="xs" onclick={() => copy(p)}>
							{#if copied === `${p.host} ${p.path}`}<CheckIcon /> Copied{:else}<CopyIcon /> Copy path{/if}
						</Button>
					{/if}
				</li>
			{/each}
		</ul>
	</section>
{:else}
	<p class="text-sm text-muted-foreground">No machine has a directory of it.</p>
{/if}
