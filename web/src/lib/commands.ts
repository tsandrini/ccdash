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
	'shellsession',
	'shell-session'
]);

/** Whether a code block of this language can be run. */
export const runnable = (lang: string | null | undefined) =>
	Boolean(lang && SHELLS.has(lang.toLowerCase()));

/** Programs and shell words a command commonly starts with: such a line is
 * a command whatever follows. Anything else has to look like one
 * (`looksRun`). */
const KNOWN = new Set(
	`alias ansible ansible-playbook apt apt-get awk bash brew bun bunx cargo cat ccdash cd chmod chown claude
	cmake cp curl cut date dd deno df diff dig direnv dnf docker docker-compose du echo env eval exec export fd
	find fish for gh git go gpg grep gunzip gzip head helm home-manager hostname if ip journalctl jq just kill
	killall kubectl less ln ls lsblk make man mkdir mount mv nc nix nix-build nix-shell nixos-rebuild node
	nohup npm npx openssl pacman ping pip pip3 pkill pnpm podman printf ps psql pwd python python3 rg rm
	rmdir rsync rustc rustup scp sed sh shutdown sleep sort source sqlite3 ss ssh ssh-keygen stat su sudo
	systemctl tail tar tee terraform time tmux touch tr uname unset until unzip uv uvx vim wc wget which while
	xargs yarn zip zsh`.split(/\s+/)
);
/** Words a command may stand behind. */
const PREFIXES = new Set([
	'sudo',
	'doas',
	'env',
	'time',
	'nohup',
	'exec',
	'command',
	'then',
	'do',
	'else'
]);
/** Where programs and scripts are kept: an absolute path elsewhere is a
 * command only with arguments after it. */
const ROOTS = /^\/(?:home|nix|usr|bin|sbin|opt|run|tmp|var|etc|srv|mnt|root)\//;
const NAME = /^[a-z][a-z0-9._+-]*$/;
const ASSIGNMENT = /^[A-Za-z_][A-Za-z0-9_]*=(?:"[^"]*"|'[^']*'|\S*)\s*/;

/**
 * How much one command of a block without a language reads as something to
 * type at a shell.
 *
 * @returns `'sure'` when it starts with a program people know, a path to
 *   one, or a name followed by what commands are followed by (a flag, a
 *   path, a quoted word, a pipe); `'maybe'` when it is only shaped like a
 *   command (`nh os switch`); `'no'` for a line of prose, of output or of a
 *   configuration.
 */
function reads(command: string): 'sure' | 'maybe' | 'no' {
	let line = command.split('\n')[0].trim();
	// NOTE: variables before a command (`FOO=1 make`); alone they are a setting, not a command
	for (let m = ASSIGNMENT.exec(line); m; m = ASSIGNMENT.exec(line)) line = line.slice(m[0].length);
	let [head = '', ...rest] = line.split(/\s+/);
	let behind = false;
	while (PREFIXES.has(head) && rest.length) {
		// NOTE: `sudo -u name command`: the flags of the word in front are skipped
		while (rest[0]?.startsWith('-')) rest.shift();
		[head = '', ...rest] = rest;
		behind = true;
	}
	if (!head) return 'no';
	if (KNOWN.has(head)) return 'sure';
	// What a shell line does not end with, and a line of a program or a configuration does.
	if (/[;{]$/.test(line) && !/\)\s*\{$/.test(line)) return 'no';
	if (/^(?:\.{1,2}|~)\//.test(head) || ROOTS.test(head)) return 'sure';
	if (head.startsWith('/')) return rest.length ? 'sure' : 'no';
	if (!NAME.test(head)) return 'no';
	// A sentence: outside of quotes, a word that ends as words in prose do.
	const bare = rest.join(' ').replace(/"[^"]*"|'[^']*'/g, '""');
	if (bare.split(' ').some((word) => /[a-z][,.:!?]$/i.test(word))) return 'no';
	const shaped = rest.some(
		(word) => /^--?(?:[A-Za-z]|$)/.test(word) || /^[~.]?\//.test(word) || /^["']/.test(word)
	);
	const piped = /\s(?:\||&&|\|\||>>?|<)\s/.test(line);
	// NOTE: a script's name alone (`pi-roll`): no word of prose stands alone with a dash in it
	const script = !rest.length && /[-_]/.test(head);
	return behind || shaped || piped || script ? 'sure' : 'maybe';
}

/**
 * Whether a code block that names no language holds commands. Claude often
 * fences the commands it hands over without one, so the language alone
 * cannot decide. A block is taken for commands when every command in it is
 * at least shaped like one and half of them or more surely are, so output,
 * configuration and prose stay as they are.
 *
 * @param code - The block's text.
 * @returns True when the block can have Run.
 *
 * @example
 * readsAsCommands('git -C ~/app add -A\ngit -C ~/app commit -m "fix"') // true
 * readsAsCommands('git apply fix.patch\nnh os switch') // true
 * readsAsCommands('error: linker `cc` not found') // false
 * readsAsCommands('listen 80;\nserver_name example.org;') // false
 */
export function readsAsCommands(code: string): boolean {
	// NOTE: nobody hands over this much to type, and it is read at every render
	if (code.length > 8000) return false;
	const commands = commandsOf(code);
	if (!commands.length || commands.length > 40) return false;
	const read = commands.map(reads);
	return !read.includes('no') && read.filter((r) => r === 'sure').length * 2 >= read.length;
}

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
 * what they printed). A leading `! ` is dropped too: Claude Code's way to
 * say "type this at my prompt". A line ending in `\` is joined with the
 * next.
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
			line = line
				.replace(PROMPT, '')
				.trimStart()
				.replace(/^! (?=\S)/, '');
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

/** What is known of a command you went through. */
type Gone = { text: string; ran: string | null; state: string; code: number | null };

/**
 * What to tell Claude of the commands it left you, once you are through them.
 *
 * @param steps - The commands, each with what came of it.
 * @returns A sentence, then a line for each that did not go as it was left; one
 *   whose exit code nobody saw is no success.
 */
export function whatRan(steps: Gone[]): string {
	const line = (s: Gone) => `\`${(s.ran ?? s.text).replace(/\n/g, ' ')}\``;
	const said = (s: Gone) =>
		s.state === 'skipped'
			? 'skipped'
			: s.state === 'waiting' || s.state === 'placed'
				? 'not run'
				: s.code
					? `failed (exit ${s.code})`
					: s.ran
						? 'changed'
						: null;
	const other = steps.filter(said).map((s) => `- ${said(s)}: ${line(s)}`);
	const unseen = steps.filter((s) => s.state === 'done' && s.code === null);
	const all = other.length
		? `I ran your commands, except:\n${other.join('\n')}`
		: unseen.length
			? 'I ran all of your commands.'
			: 'I ran all of your commands and they went well.';
	if (!unseen.length) return all;
	return unseen.length === steps.length
		? `${all}\n\nMy terminal does not tell how they ended.`
		: `${all}\n\nHow these ended is not known:\n${unseen.map((s) => `- ${line(s)}`).join('\n')}`;
}
