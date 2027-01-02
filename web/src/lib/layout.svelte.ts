// How a session's page is laid out: every part a choice of its own, and
// presets that set all of them at once. Settings of this browser: a change
// is in every open tab at once. What is arranged in place, such as where
// the dock is, is the monitor's (`monitor.svelte.ts`).
import { browser } from '$app/env';

export interface Choices {
	head: 'classic' | 'line' | 'bar';
	/** Pieces of the head that are left out. */
	bare: string[];
	/** Where ccdash's own things are: workspace and machine, search, theme. */
	scope: 'classic' | 'side' | 'strip';
	steps: 'classic' | 'lines' | 'peek' | 'aside';
	/** What a background task tells Claude when it ends. */
	told: 'classic' | 'line' | 'seam' | 'failed';
	width: 'normal' | 'wide' | 'full';
	density: 'normal' | 'compact';
	/** The minimap at the chat's edge. */
	minimap: 'off' | 'prompts' | 'chat';
	find: 'classic' | 'bar' | 'list';
	send: 'classic' | 'split';
	dock: 'classic' | 'follow' | 'stack';
	opens: 'itself' | 'hand';
	names: 'icons' | 'names';
	/** Modules that are left out. */
	off: string[];
	worktree: 'classic' | 'review';
	diff: 'room' | 'one' | 'two';
	diffwrap: 'wrap' | 'scroll';
	remarks: 'itself' | 'hand';
	commands: 'classic' | 'list';
	carry: 'itself' | 'hand';
}
export type Part = keyof Choices;

export type Def = {
	key: Part;
	name: string;
	help?: string;
	options: Record<string, string>;
	/** Any number of them; what is kept are the ones left out. */
	many?: boolean;
	/** It does nothing with the rest as it is. */
	idle?: (layout: Choices) => boolean;
};

export const GROUPS: { name: string; parts: Def[] }[] = [
	{
		name: 'Head',
		parts: [
			{
				key: 'head',
				name: 'Where it is',
				options: { classic: 'Above the chat', line: 'One line', bar: 'In the top bar' }
			},
			{
				key: 'bare',
				name: 'What it says',
				many: true,
				options: {
					time: 'Since when',
					where: 'Project, machine',
					worktrees: 'Worktrees',
					model: 'Model',
					context: 'Context',
					cost: 'Cost'
				},
				idle: (l) => l.head === 'classic'
			},
			{
				key: 'scope',
				name: "ccdash's own things",
				help: 'Workspace and machine, search, connection, theme.',
				options: { classic: 'In the top bar', side: 'On the left', strip: 'A strip on top' }
			}
		]
	},
	{
		name: 'Chat',
		parts: [
			{
				key: 'steps',
				name: 'Steps',
				options: { classic: 'Rows', lines: 'Lines', peek: 'With a peek', aside: 'Open in the dock' }
			},
			{
				key: 'told',
				name: 'Background commands',
				help: 'When one ends, as do monitors and other tasks. A report or an event always shows.',
				options: {
					classic: 'Cards',
					line: 'A line',
					seam: 'A divider',
					failed: 'Only when it failed'
				}
			},
			{
				key: 'width',
				name: 'Width',
				options: { normal: 'Normal', wide: 'Wide', full: 'All there is' }
			},
			{ key: 'density', name: 'Spacing', options: { normal: 'Normal', compact: 'Compact' } },
			{
				key: 'find',
				name: 'Find (Ctrl f)',
				options: { classic: "The browser's", bar: 'Bar', list: 'Bar and list' }
			},
			{
				key: 'minimap',
				name: 'Minimap',
				help: 'At the edge of the chat: where you are in it.',
				options: { off: 'Off', prompts: 'Your prompts', chat: 'The chat, small' }
			},
			{ key: 'send', name: 'Send', options: { classic: 'Two buttons', split: 'One button' } }
		]
	},
	{
		name: 'Dock',
		parts: [
			{
				key: 'dock',
				name: 'It shows',
				options: {
					classic: 'Tabs (the old pane)',
					follow: 'What matters now',
					stack: 'A stack of cards'
				}
			},
			{
				key: 'opens',
				name: 'It opens',
				options: { itself: 'By itself', hand: 'When I say' },
				idle: (l) => l.dock === 'classic'
			},
			{
				key: 'names',
				name: 'Its bar',
				options: { icons: 'Icons', names: 'Icons and names' },
				idle: (l) => l.dock === 'classic'
			},
			{
				key: 'off',
				name: 'Modules',
				many: true,
				options: {
					terminal: 'Terminal',
					agents: 'Agents',
					running: 'Running',
					changes: 'Worktree',
					files: 'Files',
					tasks: 'Tasks',
					notes: 'Notes',
					ran: 'Everything it ran',
					about: 'About'
				},
				idle: (l) => l.dock === 'classic'
			}
		]
	},
	{
		name: 'Worktree',
		parts: [
			{
				key: 'worktree',
				name: 'Its changes',
				options: { classic: 'A list', review: 'A review' },
				idle: (l) => l.dock === 'classic'
			},
			{
				key: 'diff',
				name: 'Diffs',
				options: { room: 'By the room', one: 'One column', two: 'Side by side' },
				idle: (l) => l.dock === 'classic' || l.worktree === 'classic'
			},
			{
				key: 'diffwrap',
				name: 'Long lines',
				help: 'Side by side they always wrap.',
				options: { wrap: 'Wrap', scroll: 'Scroll' },
				idle: (l) => l.dock === 'classic' || l.worktree === 'classic' || l.diff === 'two'
			},
			{
				key: 'remarks',
				name: 'Remarks',
				help: 'What goes along shows in the message field, and can be held back.',
				options: { itself: 'Go with my next message', hand: 'Wait until I attach them' },
				idle: (l) => l.dock === 'classic' || l.worktree === 'classic'
			}
		]
	},
	{
		name: 'Commands',
		parts: [
			{
				key: 'commands',
				name: 'Commands for you',
				options: { classic: 'One line', list: 'A list to go through' },
				idle: (l) => l.dock === 'classic'
			},
			{
				key: 'carry',
				name: 'When one went well',
				options: { itself: 'Place the next', hand: 'Wait for me' },
				idle: (l) => l.dock === 'classic' || l.commands === 'classic'
			}
		]
	}
];
const DEFS = GROUPS.flatMap((g) => g.parts);

const CALM: Choices = {
	head: 'bar',
	bare: ['model', 'cost'],
	scope: 'side',
	steps: 'lines',
	told: 'line',
	width: 'normal',
	density: 'normal',
	minimap: 'off',
	find: 'list',
	send: 'split',
	dock: 'follow',
	opens: 'itself',
	names: 'icons',
	off: [],
	worktree: 'review',
	diff: 'room',
	diffwrap: 'wrap',
	remarks: 'itself',
	commands: 'list',
	carry: 'itself'
};

export type Preset = { name: string; about: string; layout: Choices; mine?: boolean };
export const PRESETS: Preset[] = [
	{ name: 'Calm', about: 'Quiet lines; the dock follows the work', layout: CALM },
	{
		name: 'Workbench',
		about: 'Everything as cards; steps open in the dock',
		layout: { ...CALM, steps: 'aside', dock: 'stack', names: 'names', bare: [] }
	},
	{
		name: 'Terminal',
		about: 'The end of every output in a wide, tight chat',
		layout: { ...CALM, steps: 'peek', width: 'wide', density: 'compact' }
	},
	{
		name: 'Classic',
		about: 'As it was: tabs above the chat, a pane beside it',
		layout: {
			head: 'classic',
			bare: [],
			scope: 'classic',
			steps: 'classic',
			told: 'classic',
			width: 'normal',
			density: 'normal',
			minimap: 'off',
			find: 'classic',
			send: 'classic',
			dock: 'classic',
			opens: 'hand',
			names: 'icons',
			off: [],
			worktree: 'classic',
			diff: 'one',
			diffwrap: 'scroll',
			remarks: 'hand',
			commands: 'classic',
			carry: 'hand'
		}
	}
];

const KEY = 'ccdash.layout';
const MINE = 'ccdash.layout.mine';

/** Kept values that still mean something, over the preset's. */
function checked(kept: Record<string, unknown>): Choices {
	// NOTE: a part newer than what is kept is as in the preset it is nearest to
	const base = kept.dock === 'classic' ? PRESETS.find((p) => p.name === 'Classic')! : PRESETS[0];
	const out = { ...base.layout } as Record<Part, unknown>;
	for (const { key, options, many } of DEFS) {
		const value = kept[key];
		if (many && Array.isArray(value)) out[key] = value.filter((v) => v in options);
		else if (!many && typeof value === 'string' && value in options) out[key] = value;
	}
	return out as unknown as Choices;
}
const read = (key: string, none: string) => {
	try {
		return JSON.parse((browser && localStorage.getItem(key)) || none);
	} catch {
		return JSON.parse(none);
	}
};

const same = (a: Choices, b: Choices) =>
	DEFS.every(({ key, many }) =>
		many
			? [...(a[key] as string[])].sort().join() === [...(b[key] as string[])].sort().join()
			: a[key] === b[key]
	);

const ownPresets = () =>
	(read(MINE, '[]') as Preset[]).map((p) => ({
		...p,
		mine: true,
		layout: checked({ ...p.layout })
	}));

class LayoutState {
	now = $state<Choices>(checked(read(KEY, '{}')));
	mine = $state<Preset[]>(ownPresets());
	/** The switches are in view. */
	open = $state(false);

	constructor() {
		if (!browser) return;
		addEventListener('storage', ({ key }) => {
			if (key === KEY) this.now = checked(read(KEY, '{}'));
			if (key === MINE) this.mine = ownPresets();
		});
	}

	/** The preset that is on; none for a mix of your own. */
	get preset(): Preset | undefined {
		return [...PRESETS, ...this.mine].find((p) => same(p.layout, this.now));
	}
	set(changes: Partial<Choices>) {
		this.now = { ...this.now, ...changes };
		localStorage.setItem(KEY, JSON.stringify(this.now));
	}
	/** One of several goes in or out. */
	flip(key: 'bare' | 'off', id: string) {
		const out = this.now[key];
		this.set({ [key]: out.includes(id) ? out.filter((x) => x !== id) : [...out, id] });
	}
	/** @returns Why it cannot have that name; null once it is kept. */
	save(name: string): string | null {
		const taken = PRESETS.find((p) => p.name.toLowerCase() === name.toLowerCase());
		if (taken) return `${taken.name} is one of those that are always here: give yours another name`;
		const preset = { name, about: '', layout: $state.snapshot(this.now) as Choices, mine: true };
		this.#keep([...this.mine.filter((p) => p.name !== name), preset]);
		return null;
	}
	drop(name: string) {
		this.#keep(this.mine.filter((p) => p.name !== name));
	}
	#keep(mine: Preset[]) {
		this.mine = mine;
		localStorage.setItem(MINE, JSON.stringify(mine));
	}
}
export const layout = new LayoutState();
