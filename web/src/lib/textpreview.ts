// The preview of a text the hub keeps (an instruction, a skill's file):
// markdown rendered for reading, with nothing of the text run or fetched,
// since it may be another writer's draft. A prompt's own preview is the
// composer's; this one is for the composer's field in its plain mode.
import { Marked } from 'marked';

const written = (text: string): string =>
	text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** Where a link of such a text may lead: the web, a mail address, a place
 * of the page or of the panel. */
const LEADS = /^(https?:|mailto:|#|\/(?!\/))/i;

const kept = new Marked({
	renderer: {
		html: ({ text }) => written(text),
		image: ({ text, href }) => written(`[picture: ${text || href}]`)
	},
	walkTokens(token) {
		if (token.type === 'link' && !LEADS.test(token.href)) token.href = '#';
	}
});

/** A frontmatter at the head of a text, as Claude Code finds it. */
const FRONT = /^---\r?\n([\s\S]*?)\r?\n---[ \t]*(\r?\n|$)/;

/**
 * The HTML of a kept text's preview. Raw HTML is written out as the
 * characters it is, a picture is its words (nothing is fetched), a link
 * that is no web or mail address and no place of the panel leads nowhere,
 * and a frontmatter is shown as the block it is: left to markdown it
 * would read as a rule and a heading.
 *
 * @param text - The text, markdown.
 * @returns HTML that is safe to set as it is.
 *
 * @example
 * previewHtml('<b>x</b>') // '<p>&lt;b&gt;x&lt;/b&gt;</p>\n'
 */
export function previewHtml(text: string): string {
	const front = FRONT.exec(text);
	const shown = front ? `\`\`\`yaml\n${front[1]}\n\`\`\`\n\n${text.slice(front[0].length)}` : text;
	return kept.parse(shown, { async: false });
}
