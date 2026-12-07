<script lang="ts">
	// Offered beside a setting that is not at its default, or that a
	// workspace or project has its own value for.
	let { onreset, title = 'Back to its default' }: { onreset: () => void; title?: string } =
		$props();
</script>

<button
	type="button"
	class="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
	{title}
	data-testid="setting-reset"
	onclick={onreset}>Reset</button
>
