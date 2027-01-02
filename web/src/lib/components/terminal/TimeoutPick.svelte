<script lang="ts">
	// How long a shell may sit idle before it is ended: as the shared
	// setting says, one of the usual times, never, or any time that is
	// typed (`45m`, `3h`, `2 days`).
	import { SmartSelect, type Choice } from '#lib/components/ui/smart-select/index.js';
	import { shared } from '#lib/settings.svelte.js';
	import { IDLE_HOURS, parseTime, timeoutWords, USUAL_MINS } from '#lib/shell-idle.js';

	let {
		value = $bindable(null),
		disabled = false,
		class: className = '',
		onchange
	}: {
		/** The minutes; 0 is never, null as the shared setting says. */
		value?: number | null;
		disabled?: boolean;
		/** Classes of the trigger. */
		class?: string;
		onchange?: (mins: number | null) => void;
	} = $props();

	const SHARED = 'shared';
	const everywhere = $derived(shared.get<number>(IDLE_HOURS) * 60);

	const row = (mins: number): Choice => ({
		value: String(mins),
		label: mins ? timeoutWords(mins) : 'Never',
		group: 'For this one'
	});
	const options = $derived.by((): Choice[] => {
		const times = value && !USUAL_MINS.includes(value) ? [...USUAL_MINS, value] : USUAL_MINS;
		return [
			{
				value: SHARED,
				label: everywhere ? timeoutWords(everywhere) : 'Never',
				hint: 'the default, from Settings',
				group: 'As for every shell'
			},
			...[...times].sort((a, b) => a - b).map(row),
			row(0)
		];
	});
	const custom = (text: string): Choice | null => {
		const mins = parseTime(text);
		return mins === null ? null : row(mins);
	};
</script>

<SmartSelect
	bind:value={
		() => (value === null ? SHARED : String(value)),
		(picked) => (value = picked === SHARED ? null : Number(picked))
	}
	{options}
	{custom}
	{disabled}
	needs="shells:use"
	label="Idle timeout"
	searchPlaceholder="Or type one: 45m, 3h, 2 days"
	empty="A time is a number and a unit: 45m, 3h, 2 days."
	class={className}
	onchange={() => onchange?.(value)}
/>
