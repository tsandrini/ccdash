// Every setting the Settings area shows, in one list for its search and
// for the palette: the shared ones (from the hub's definitions), this
// device's, and what the deployment's files say. Each with the address of
// its row.

import { folded, hasWords, searchWords } from './match';
import { DEVICE_SETTINGS, SECTIONS, type Section } from './settings';
import { DEFINITIONS } from './settings.svelte';

export type Found = {
	/** The row's id: a setting's key. */
	id: string;
	label: string;
	help: string;
	section: Section;
	where: 'shared' | 'device' | 'file';
	/** The row's address. */
	href: string;
};

/** The section a shared setting is drawn in, by the first part of its key. */
const SHARED_IN: Record<string, Section> = {
	composer: 'composer',
	attachments: 'composer',
	agents: 'composer',
	appearance: 'appearance',
	graph: 'appearance',
	notify: 'notifications',
	terminals: 'terminals',
	knowledge: 'knowledge',
	projects: 'knowledge',
	private: 'devices'
};
/** Shared settings set where they are used, with no row in Settings. */
const ELSEWHERE = new Set([
	'graph.physics',
	'private.project',
	'projects.pinned',
	'projects.order',
	'projects.small'
]);

/** What the deployment's files say, as Settings › Deployment lists it. */
const DEPLOYMENT: [string, string, string][] = [
	['deployment.workspace', 'Workspace sync', 'workspace.enable: the workspace root travels'],
	['deployment.worktree_sync', 'Worktrees travel', 'worktrees.sync'],
	['deployment.attachments', 'Attachments', 'attachments.enable: photos and files with a prompt'],
	['deployment.retention', 'History is kept', 'store.retention_days: how long, deleted by age'],
	['deployment.text_days', 'The texts are kept', 'store.text_days: prompts, replies, tool output'],
	['deployment.size', 'The database', 'How large it is and where the space goes']
];

const at = (section: Section, id: string) => `/settings/${section}#${id}`;

/** Every setting with a row in Settings. */
export const SETTINGS_INDEX: Found[] = [
	...DEFINITIONS.filter((def) => !ELSEWHERE.has(def.key) && SHARED_IN[def.section]).map(
		(def): Found => ({
			id: def.key,
			label: def.label,
			help: def.help,
			section: SHARED_IN[def.section],
			where: 'shared',
			href: at(SHARED_IN[def.section], def.key)
		})
	),
	...DEVICE_SETTINGS.map((d): Found => ({
		...d,
		id: d.key,
		where: 'device',
		href: at(d.section, d.key)
	})),
	{
		id: 'devices.pair',
		label: 'Connect a device',
		help: 'A link and a QR code that pair a phone or another browser, with what it may do',
		section: 'devices',
		where: 'device',
		href: at('devices', 'devices.pair')
	},
	{
		id: 'devices.key',
		label: 'Make a key',
		help: 'A token for a program, shown once: with what it may do and an expiry',
		section: 'devices',
		where: 'shared',
		href: at('devices', 'devices.key')
	},
	...DEPLOYMENT.map(([id, label, help]): Found => ({
		id,
		label,
		help,
		section: 'deployment',
		where: 'file',
		href: at('deployment', id)
	}))
];

/** A section's name. */
export const sectionLabel = (section: Section) =>
	SECTIONS.find(([id]) => id === section)?.[1] ?? section;

/**
 * The settings a search finds: every word in the setting's name, its help,
 * its key or its section, in any order.
 *
 * @param query - What was typed.
 * @returns The settings found, in the sections' order; none for an empty search.
 */
export function findSettings(query: string): Found[] {
	const words = searchWords(query);
	if (!words.length) return [];
	return SETTINGS_INDEX.filter((s) =>
		hasWords(folded(`${s.label} ${s.help} ${s.id} ${sectionLabel(s.section)}`), words)
	);
}
