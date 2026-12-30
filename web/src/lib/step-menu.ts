// The context menus of the chat: a step's, a message's, a prompt's.
import CopyIcon from '@lucide/svelte/icons/copy';
import ExpandIcon from '@lucide/svelte/icons/maximize-2';
import LinkIcon from '@lucide/svelte/icons/link';
import MessageSquareQuoteIcon from '@lucide/svelte/icons/message-square-quote';
import PlayIcon from '@lucide/svelte/icons/play';
import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
import SearchIcon from '@lucide/svelte/icons/search';
import { copyAndSay } from './copied';
import { compose, find } from './find.svelte';
import type { Menu, MenuItem } from './menu';
import { plainText, type Tool } from './outcome';
import type { Runner } from './run.svelte';
import { dock } from './dock.svelte';
import { layout } from './layout.svelte';

const copy = (id: string, label: string, text: string): MenuItem => ({
	id,
	label,
	icon: CopyIcon,
	run: () => void copyAndSay(text)
});
const quote = (text: string) =>
	text
		.trim()
		.split('\n')
		.slice(0, 40)
		.map((l) => `> ${l}`)
		.join('\n') + '\n\n';

export function stepMenu(t: Tool, runner?: Runner): Menu {
	const command = t.command ?? t.summary;
	const output = plainText(t.output ?? '');
	return {
		label: t.description ?? t.summary ?? t.name,
		groups: [
			[
				...(output && layout.now.dock !== 'classic'
					? [
							{
								id: 'large',
								label: 'Open beside the chat',
								icon: ExpandIcon,
								run: () => dock.showStep(t)
							}
						]
					: []),
				{
					id: 'ask',
					label: 'Ask about this…',
					icon: MessageSquareQuoteIcon,
					about: 'Quotes it in your message',
					why: compose.why,
					run: () => compose.add(quote(`${command}\n${output.split('\n').slice(-12).join('\n')}`))
				}
			],
			[
				...(command
					? [
							copy(
								'copy-command',
								t.name === 'Bash' ? 'Copy command' : 'Copy what it was asked',
								command
							)
						]
					: []),
				...(output ? [copy('copy-output', 'Copy output', output)] : [])
			],
			t.name === 'Bash' && runner?.able()
				? [
						{
							id: 'run',
							label: 'Run it yourself…',
							icon: PlayIcon,
							about: 'Placed in a terminal, not sent',
							run: () => runner.run([command])
						}
					]
				: []
		]
	};
}

export function textMenu(text: () => string, at: string, mine: boolean): Menu {
	return {
		label: mine ? 'Your prompt' : 'Claude’s answer',
		groups: [
			[
				mine
					? {
							id: 'again',
							label: 'Use it again',
							icon: RotateCcwIcon,
							about: 'Puts it into the message field',
							why: compose.why,
							run: () => compose.add(text())
						}
					: {
							id: 'ask',
							label: 'Quote in your message…',
							icon: MessageSquareQuoteIcon,
							why: compose.why,
							run: () => compose.add(quote(text()))
						},
				copy('copy', 'Copy', text())
			],
			[
				{ id: 'find', label: 'Find in this session…', icon: SearchIcon, run: () => find.show() },
				{
					id: 'link',
					label: 'Copy a link to here',
					icon: LinkIcon,
					run: () => void copyAndSay(`${location.origin}${location.pathname}?at=${at}`, 'Link')
				}
			]
		]
	};
}
