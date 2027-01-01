// The Settings area: its sections (one route each under `/settings/`), and
// the settings a device keeps for itself, defined once as the shared ones
// are on the hub: so a row's words, the search and the palette agree.

import type { SettingScope } from './api/types';

export const SECTIONS = [
	['composer', 'Composer'],
	['appearance', 'Appearance'],
	['notifications', 'Notifications'],
	['terminals', 'Terminals'],
	['knowledge', 'Knowledge'],
	['devices', 'Devices'],
	['deployment', 'Deployment']
] as const;
export type Section = (typeof SECTIONS)[number][0];

/** Sections that were, and where their content is now. */
const MOVED: Record<string, Section> = { machines: 'deployment', history: 'deployment' };

/** The section an address names; the first one for a name that is none. */
export const sectionOf = (name: string | undefined): Section =>
	SECTIONS.find(([id]) => id === name)?.[0] ?? MOVED[name ?? ''] ?? SECTIONS[0][0];

/** A setting this device keeps for itself (in the browser), or one the
 * hub keeps for this device alone. */
export type DeviceSetting = { key: string; section: Section; label: string; help: string };

export const DEVICE_SETTINGS: DeviceSetting[] = [
	{
		key: 'device.theme',
		section: 'appearance',
		label: 'Theme',
		help: 'System follows the light or dark mode of the device.'
	},
	{
		key: 'device.scheme',
		section: 'appearance',
		label: 'Colours',
		help: 'Wallpaper takes the colours a machine makes of its wallpaper, and changes with them.'
	},
	{
		key: 'device.text_size',
		section: 'appearance',
		label: 'Size',
		help: 'Text, buttons and spacing change together.'
	},
	{
		key: 'device.layout',
		section: 'appearance',
		label: 'Layout of a session',
		help: "How a session's page is laid out. Part by part, and to keep a mix of your own, it is Layout on that page."
	},
	{
		key: 'device.motion',
		section: 'appearance',
		label: 'Animations',
		help: 'Reduced lets things fade but not move. A device that asks its apps for less motion gets Reduced also when this says Normal.'
	},
	{
		key: 'device.code_wrap',
		section: 'appearance',
		label: 'Wrap long lines in code blocks and diffs',
		help: 'Off, a long line scrolls sideways. The button on every code block flips this too.'
	},
	{
		key: 'device.dictation_host',
		section: 'composer',
		label: 'Dictation is put into words on',
		help: 'The microphone in a message field records; a machine makes words of the recording, which land in the field for you to read over and send. The recording is not kept.'
	},
	{
		key: 'device.edit_host',
		section: 'composer',
		label: 'Edit in an editor opens on',
		help: "Ctrl g opens the draft in an editor on a machine, through its collector. Auto is the machine this device sits at, else the session's own, else the first that can."
	},
	{
		key: 'device.push',
		section: 'notifications',
		label: 'Push notifications',
		help: 'A session that waits for you, a turn that ended: as a notification of this device, a phone or a desktop browser, with the panel closed too.'
	},
	{
		key: 'device.push_desk',
		section: 'notifications',
		label: 'This device is at my desk',
		help: 'A browser on the computer you work at: it is notified within seconds, in the place of a desktop notification. Off for a phone, which waits longer, so that what you answer at the desk never reaches it.'
	},
	{
		key: 'device.push_kinds',
		section: 'notifications',
		label: 'Notify this device about',
		help: 'Other devices keep their own choice.'
	},
	{
		key: 'device.token',
		section: 'devices',
		label: "This device's token",
		help: 'What this device shows the hub to be let in.'
	},
	{
		key: 'device.install',
		section: 'devices',
		label: 'Install as an app',
		help: 'The panel in a window of its own, with its icon among the apps.'
	},
	{
		key: 'device.private',
		section: 'devices',
		label: 'Shows private projects',
		help: 'Off: they are left out everywhere on this device, notifications too, until Shift p shows them for a few minutes.'
	}
];

const BY_KEY = Object.fromEntries(DEVICE_SETTINGS.map((d) => [d.key, d]));

/** A device setting's words. Throws for a key that is none: a mistake in the code. */
export function deviceSetting(key: string): DeviceSetting {
	const found = BY_KEY[key];
	if (!found) throw new Error(`no device setting ${key}`);
	return found;
}

/** What a browser says it is, in a few words, for a device that has no label. */
export const deviceName = (userAgent: string | null) =>
	(userAgent || '')
		.match(/(Firefox|Chrome|Safari)\/[\d.]+|Android|iPhone|Linux|Windows|Mac/g)
		?.join(' ') || 'unknown device';

const HERE: Record<SettingScope, string> = {
	everywhere: 'everywhere',
	workspace: 'this workspace',
	project: 'this project'
};

/**
 * Says where a value shown at a workspace or a project comes from.
 *
 * @param from - where the value in effect is set; null for the default
 * @param at - the place the row is shown at
 * @returns the words, and whether the place has its own value
 */
export function originOf(
	from: SettingScope | null,
	at: SettingScope
): { text: string; own: boolean; title: string } {
	if (from === at) {
		return {
			text: `Set for ${HERE[at]}`,
			own: true,
			title: `${HERE[at][0].toUpperCase()}${HERE[at].slice(1)} has its own value: Reset gives it back to what is above`
		};
	}
	const above =
		from === 'workspace' ? 'its workspace' : from === 'everywhere' ? 'everywhere' : null;
	return {
		text: above ? `As ${above}` : 'Default',
		own: false,
		title: above
			? `Not set for ${HERE[at]}: the value ${above === 'everywhere' ? 'set everywhere' : 'of its workspace'} is in effect. Changing it here sets it for ${HERE[at]} only`
			: `Not set anywhere: the default is in effect. Changing it here sets it for ${HERE[at]} only`
	};
}

/** What a value reads as in a sentence: on or off, a choice's name, else as it is written. */
export function sayValue(
	kind: { type: string; options?: { value: unknown; label: string }[] },
	value: unknown
): string {
	if (typeof value === 'boolean') return value ? 'on' : 'off';
	const option = kind.options?.find((o) => o.value === value);
	if (option) return option.label;
	return typeof value === 'string' ? value : JSON.stringify(value);
}
