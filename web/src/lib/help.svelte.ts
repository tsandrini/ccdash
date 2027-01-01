// The panel's help: one dialog with every key, opened with `?` anywhere
// outside a field, from the rail, or from the composer's menu.

/** A group of keys: where they work, then `[keys, what they do]` rows. */
export type KeyGroup = { title: string; note?: string; keys: [string, string][] };

export const KEY_GROUPS: KeyGroup[] = [
	{
		title: 'Everywhere',
		keys: [
			['Ctrl k', 'Search everything: sessions, notes, pages'],
			['c', 'Make something: a session, a project, a note; then the letter beside it'],
			['a', 'Actions: what can be done with what the page shows'],
			['Right click', 'What can be done with a session, a project; with Shift the browser’s menu'],
			['/', "Into the page's search, or the one of the sessions beside it"],
			['?', 'This help'],
			['Shift p', 'Show private projects for a few minutes, or hide them again'],
			['Esc', 'Close a dialog, a menu or a sheet'],
			['Double click', 'On the edge of a column you resized: its usual size']
		]
	},
	{
		title: 'A table',
		keys: [
			['Esc', 'In the search: empty it'],
			['Shift click', 'On a column header: sort by it as a second key']
		]
	},
	{
		title: 'Reviewing a worktree',
		note: 'With the review on the whole page, or under the pointer.',
		keys: [
			['j k', 'The next file and the one before'],
			['v', 'Seen, and on to the next'],
			['n p', 'The next change and the one before'],
			['o', 'Open or fold it'],
			['/', 'Filter the files'],
			['Ctrl f', 'Find in all of the changes'],
			['r', 'Say something about the file; a click on a line’s number, about the line'],
			['Esc', 'Back beside the chat']
		]
	},
	{
		title: 'A terminal',
		keys: [
			['Ctrl ⌫', 'Cut the word before the cursor (the browser keeps Ctrl w)'],
			['Ctrl Shift c', 'Copy the selection'],
			['Ctrl Shift v', 'Paste'],
			['Any other key', 'Goes to the shell: Ctrl k, Esc and ? too']
		]
	},
	{
		title: 'A session',
		keys: [
			['i', 'Into the message field'],
			['Ctrl f', 'Find in this session; Enter goes to the next place'],
			['Ctrl j', 'To the open question or permission prompt'],
			['Ctrl .', 'Stop the turn'],
			['Ctrl Shift 1–9', 'Send that quick reply']
		]
	},
	{
		title: 'A video or a sound',
		note: 'Once it has been clicked, or is open over the page.',
		keys: [
			['Space', 'Play and pause'],
			['← →', 'Five seconds back and on; over the page they go to the next file'],
			[', .', 'A video: one frame back and on'],
			['m', 'Sound off and on'],
			['f', 'A video: fill the screen, and back']
		]
	},
	{
		title: 'Writing a prompt',
		note: 'Enter is always a new line, so a long prompt never goes out by accident.',
		keys: [
			['Ctrl Enter', 'Send'],
			['Ctrl Shift Enter', 'Next prompt: hand the text over without starting a turn'],
			['Ctrl ↑ ↓', 'Walk the prompt history'],
			['Ctrl r', 'Search the prompt history'],
			['Ctrl g', 'Edit in your editor on a machine'],
			['Ctrl Shift f', 'Expand the field to the screen, and back'],
			['/', 'Skills, at the start of the message'],
			['[[', 'Link a note'],
			['/  ./  ../  ~/', "A path: the names there, from the session's machine"],
			['Tab, Shift Tab, ↑ ↓', 'In that list: pick a name; Enter takes it, Esc closes the list'],
			['Ctrl v, or a drop', 'Attach a copied screenshot or file'],
			['Ctrl Shift d', 'Dictate: record, then Done; the words land at the cursor']
		]
	},
	{
		title: 'Formatting',
		note: 'The Aa button shows these as a bar above the field.',
		keys: [
			['Ctrl b', 'Bold'],
			['Ctrl i', 'Italic'],
			['Ctrl e', 'Code block around the selection'],
			['Ctrl p', 'Preview the markdown']
		]
	},
	{
		title: 'Vim mode',
		note: 'Off until Settings › Composer turns it on; the vimrc there adds maps.',
		keys: [
			['Esc', 'Normal mode'],
			[':w', 'Keep the draft now'],
			[':x  :q', 'Done: leave the field, or the expanded view'],
			[', then two characters', 'Hop: jump to a match in view']
		]
	},
	{
		title: 'Prompt history',
		keys: [
			['↑ ↓', 'Move through the prompts'],
			['Enter', 'Use the prompt'],
			['Shift Enter', 'Insert it at the cursor instead']
		]
	}
];

class Help {
	open = $state(false);

	show() {
		this.open = true;
	}
}

export const help = new Help();
