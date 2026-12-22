// The models and effort levels the start sheet offers, made of what the
// picked host's Claude Code says it runs (`LaunchTarget.models`): the
// aliases it resolves itself, which follow the newest release, and the
// versions by their full names. No version is written down here, so none
// is missing after a release; anything else `claude --model` takes can
// still be typed.

import type { HostModel } from './api/types';
import type { Choice } from './components/ui/smart-select/choice';

const LATEST = 'Latest';
const VERSIONS = 'Versions';

/** The first row: `''` leaves the choice to the host. */
const DEFAULT: Choice = {
	value: '',
	label: 'Default',
	hint: "The host's own setting",
	group: LATEST
};

const alias = (value: string, label: string, description: string): HostModel => ({
	value,
	resolved: null,
	label,
	description,
	efforts: []
});

/** What every Claude Code takes, for a host that has not said what it runs
 * (an older collector, a Claude Code that did not answer). */
const ALIASES: readonly HostModel[] = [
	alias('fable', 'Fable', 'For your toughest challenges'),
	alias('opus', 'Opus', 'For complex work and everyday tasks'),
	alias('sonnet', 'Sonnet', 'Fast and capable, for everyday coding'),
	alias('haiku', 'Haiku', 'Fastest, for quick and small tasks')
];

/**
 * A model's full name as people say it.
 *
 * @param model - The full name, or null for none.
 * @returns The family and version; a name of another shape as it is.
 *
 * @example
 * modelName('claude-opus-5-5') // 'Opus 5.5'
 * modelName('claude-haiku-4-5-20251001') // 'Haiku 4.5'
 */
export function modelName(model: string | null): string | null {
	if (!model) return null;
	// NOTE: a date may follow the version, or stand where the minor would
	const m = model.match(/^claude-([a-z]+)-(\d+)(?:-(\d{1,2})(?!\d))?/);
	if (!m) return model;
	const family = m[1][0].toUpperCase() + m[1].slice(1);
	return m[3] ? `${family} ${m[2]}.${m[3]}` : `${family} ${m[2]}`;
}

const LONG = '[1m]';

/** {@link modelName}, telling a 1M context variant from the plain one. */
const versionName = (full: string) =>
	`${modelName(full)}${full.endsWith(LONG) ? ' (1M context)' : ''}`;

/** Whether a row's name stands for another one that changes with releases. */
const isAlias = (m: HostModel) => !m.value.includes('claude-') && m.resolved !== m.value;

function aliasRow(m: HostModel): Choice {
	const now = m.resolved && versionName(m.resolved);
	return {
		value: m.value,
		label: m.value[0].toUpperCase() + m.value.slice(1),
		// NOTE: some accounts' descriptions open with the version already
		hint:
			now && !m.description.startsWith(now)
				? [now, m.description].filter(Boolean).join(' · ')
				: m.description,
		meta: m.value,
		group: LATEST
	};
}

const versionRow = (value: string, label: string, hint: string): Choice => ({
	value,
	label,
	hint,
	meta: value,
	group: VERSIONS
});

/**
 * The start sheet's models for a host: its default, the aliases with the
 * version each is now, then every version it lists or an alias stands for,
 * a family at a time, in Claude Code's order.
 *
 * @param models - What the host said it runs; empty offers the aliases alone.
 * @returns The rows of the select, unique by value.
 */
export function modelChoices(models: readonly HostModel[]): Choice[] {
	const listed = models.length ? models : ALIASES;
	const families = new Map<string, Map<string, Choice>>();
	for (const m of listed) {
		const row = isAlias(m)
			? m.resolved && versionRow(m.resolved, versionName(m.resolved), m.description)
			: versionRow(m.value, m.label, m.description);
		if (!row) continue;
		const family = row.label.split(' ')[0];
		const rows = families.get(family) ?? new Map<string, Choice>();
		if (!rows.has(row.value)) rows.set(row.value, row);
		families.set(family, rows);
	}
	return [
		DEFAULT,
		...listed.filter(isAlias).map(aliasRow),
		...[...families.values()].flatMap((rows) => [...rows.values()])
	];
}

/** The effort levels a session can start on (`EFFORTS` in
 * crates/core/src/actions.rs); `''` leaves it to the model and the host. */
const EFFORTS: readonly Choice[] = [
	{ value: '', label: 'Default', hint: "The model's or the host's own" },
	{ value: 'low', label: 'Low', hint: 'Quick and terse, for simple tasks' },
	{ value: 'medium', label: 'Medium', hint: 'Balanced' },
	{ value: 'high', label: 'High', hint: 'Thorough, for demanding work' },
	{ value: 'xhigh', label: 'Extra high', hint: 'Long coding and agentic work', meta: 'xhigh' },
	{ value: 'max', label: 'Max', hint: 'When correctness matters more than cost' }
];

/**
 * The effort levels to offer beside a model.
 *
 * @param models - What the host said it runs.
 * @param model - The picked model, an alias or a full name; `''` for the
 * host's own.
 * @returns The levels that model takes, all of them for one the host does
 * not list; the default always.
 */
export function effortChoices(models: readonly HostModel[], model: string): Choice[] {
	const name = model.endsWith(LONG) ? model.slice(0, -LONG.length) : model;
	const known = [model, name]
		.filter(Boolean)
		.map((n) => models.find((m) => m.value === n || m.resolved === n))
		.find(Boolean);
	if (!known) return [...EFFORTS];
	if (!known.efforts.length) return [{ ...EFFORTS[0], hint: 'This model takes no effort level' }];
	return EFFORTS.filter((e) => !e.value || known.efforts.includes(e.value));
}

// NOTE: mirrors `valid_model` in crates/core/src/actions.rs, which has the last word
const MODEL_NAME = /^[A-Za-z0-9._[\]][A-Za-z0-9._[\]-]{0,63}$/;

/**
 * A row for a model name the host did not list, so one it does not know
 * yet can be started on.
 *
 * @param name - What was typed.
 * @returns The row, or null when the collector would refuse the name.
 *
 * @example
 * customModel('claude-opus-5-5[1m]')?.label // 'claude-opus-5-5[1m]'
 */
export function customModel(name: string): Choice | null {
	return MODEL_NAME.test(name)
		? { value: name, label: name, hint: 'Use this model name as typed' }
		: null;
}
