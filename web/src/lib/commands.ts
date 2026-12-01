// A block of shell commands cut into the commands it holds, for Run: each
// is put at a shell's prompt by itself. A command is a line, or several
// when the first leaves something open: a quote, a here-document, a block
// (`for … done`, `if … fi`, fish's `… end`, `{ … }`), a trailing `\`, `|`,
// `&&` or `||`. This is no shell parser: it only has to keep together what
// a shell would wait on, for the commands people are handed in a reply.

/** The languages of a code block whose lines are commands. */
const SHELLS = new Set([
	'bash',
	'sh',
	'shell',
	'zsh',
	'fish',
	'console',
	'terminal',
	'shellsession'
]);

/** Whether a code block of this language can be run. */
export const runnable = (lang: string | null | undefined) =>
	Boolean(lang && SHELLS.has(lang.toLowerCase()));

const OPENERS = new Set([
	'if',
	'for',
	'while',
	'until',
	'case',
	'select',
	'{',
	'begin',
	'switch',
	'function'
]);
const CLOSERS = new Set(['fi', 'done', 'esac', '}', 'end']);
/** Words after which a command's name follows. */
const LEADERS = new Set(['do', 'then', 'else', 'elif', 'if', 'while', 'until', '{', '!', 'time']);

/** What the lines so far leave open. */
type Open = { quote: '"' | "'" | null; heredoc: string | null; depth: number };

/**
 * Reads one line into `open`.
 *
 * @returns What its end asks of the next line: `'\\'` to be joined to it,
 *   `'|'` to follow it, or nothing.
 */
function scan(line: string, open: Open): '\\' | '|' | null {
	let word = '';
	let command = open.quote === null;
	let trailing = false;
	const end = () => {
		if (!word) return;
		if (command && OPENERS.has(word)) open.depth += 1;
		else if (command && CLOSERS.has(word)) open.depth = Math.max(0, open.depth - 1);
		command = LEADERS.has(word);
		word = '';
	};
	for (let i = 0; i < line.length; i++) {
		const c = line[i];
		if (open.quote) {
			if (c === '\\' && open.quote === '"') i++;
			else if (c === open.quote) open.quote = null;
			continue;
		}
		if (c === '\\') {
			if (i === line.length - 1) return '\\';
			word += line[++i];
			trailing = false;
		} else if (c === "'" || c === '"') {
			open.quote = c;
			word += c;
			trailing = false;
		} else if (c === '#' && !word) break;
		else if (c === '<' && line[i + 1] === '<' && line[i + 2] !== '<' && line[i - 1] !== '<') {
			const here = /^<<-?\s*(['"]?)([A-Za-z_][\w.-]*)\1/.exec(line.slice(i));
			if (here) {
				open.heredoc = here[2];
				i += here[0].length - 1;
				end();
			} else word += c;
		} else if (/\s/.test(c)) end();
		else if (';|&()'.includes(c)) {
			end();
			command = true;
			trailing = c === '|' || (c === '&' && line[i - 1] === '&');
		} else {
			word += c;
			trailing = false;
		}
	}
	end();
	return trailing ? '|' : null;
}

/**
 * The commands of a block, in order. Blank lines and comment lines between
 * commands are left out; a leading `$ ` is dropped, and in a block that
 * has such prompts only the lines after one are commands (the rest is
 * what they printed). A line ending in `\` is joined with the next.
 *
 * @param code - The block's text.
 * @returns The commands; one may span lines.
 *
 * @example
 * commandsOf('git add -A\n# then\ngit commit \\\n  -m "x"')
 * // ['git add -A', 'git commit -m "x"']
 * commandsOf('for f in *; do\n  echo $f\ndone\nls')
 * // ['for f in *; do\n  echo $f\ndone', 'ls']
 */
export function commandsOf(code: string): string[] {
	const out: string[] = [];
	const lines = code.replace(/\r\n/g, '\n').split('\n');
	const PROMPT = /^\s*\$ /;
	const prompted = lines.some((line) => PROMPT.test(line));
	let open: Open = { quote: null, heredoc: null, depth: 0 };
	let command: string | null = null;
	/** The last line ended in `\`: the next continues it on the same line. */
	let joined = false;
	let follows = false;
	const flush = () => {
		if (command?.trim()) out.push(command.replace(/\s+$/, ''));
		command = null;
		joined = follows = false;
		open = { quote: null, heredoc: null, depth: 0 };
	};
	for (const raw of lines) {
		if (open.heredoc !== null) {
			command += `\n${raw}`;
			if (raw.trim() === open.heredoc) open.heredoc = null;
			if (open.heredoc === null && !open.quote && !open.depth && !follows) flush();
			continue;
		}
		let line = raw;
		if (command === null) {
			if (prompted && !PROMPT.test(line)) continue;
			line = line.replace(PROMPT, '').trimStart();
			if (!line.trim() || line.startsWith('#')) continue;
			command = '';
		}
		const quoted = open.quote !== null;
		const ends = scan(line, open);
		if (joined) command += ` ${line.trimStart()}`;
		else command += command ? `\n${line}` : line;
		joined = ends === '\\' && !quoted;
		if (joined) command = command.replace(/\\$/, '').trimEnd();
		follows = ends === '|';
		if (!joined && !follows && !open.quote && !open.depth && open.heredoc === null) flush();
	}
	flush();
	return out;
}
