<script lang="ts">
	// Offered beside a setting that is not at its default, or that a
	// workspace or project has its own value for.
	let {
		onreset,
		title = 'Back to its default',
		locked,
		held
	}: {
		onreset: () => void;
		title?: string;
		/** Why this token cannot reset it: the link is off and says so. */
		locked?: string;
		/** Why it cannot though it holds the permission (`SettingRow`). */
		held?: string;
	} = $props();
</script>

<button
	type="button"
	class="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground disabled:opacity-50"
	title={locked ?? held ?? title}
	disabled={locked !== undefined || held !== undefined}
	data-denied={locked === undefined ? undefined : ''}
	data-off={locked === undefined && held !== undefined ? '' : undefined}
	data-testid="setting-reset"
	onclick={onreset}>Reset</button
>
