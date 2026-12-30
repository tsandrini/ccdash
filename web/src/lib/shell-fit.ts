// Whether a command Claude wrote runs in the shell it is placed in. Claude
// writes for bash; fish reads most of it, and refuses some of it outright.

/** At the start of a command: of the text, or after what ends one. */
const START = String.raw`(?:^|[;&|\n(]\s*|\b(?:do|then|else)\s+)`;
const SHAPE = [
	new RegExp(`${START}(?:for|while|until)\\b[\\s\\S]*(?:;|\\n)\\s*do\\b`),
	new RegExp(`${START}if\\b[\\s\\S]*(?:;|\\n)\\s*then\\b`),
	new RegExp(`${START}case\\b[\\s\\S]*\\bin\\b`),
	/(?:^|[;&|\n]\s*)\(/,
	/(?<!<)<<-?\s*(?:['"]|[A-Za-z_])/,
	/[<>]\(/,
	/\$'/,
	new RegExp(`${START}\\[\\[`),
	new RegExp(`${START}[A-Za-z_]\\w*\\+?=(?:\\S*)\\s*(?:$|[;&|\\n])`),
	new RegExp(`${START}\\w+\\s*\\(\\)`)
];
/** What fish does not read between double quotes either. */
const INSIDE = [/\$\(\(/, /\$(?![A-Za-z_(])/, /`/];

/** The text without what is quoted: `whole` takes the double quotes' text too. */
const bared = (text: string, whole: boolean) =>
	text.replace(/\\[\s\S]|'[^']*'|"(?:\\[\s\S]|[^"\\])*"/g, (m) =>
		m[0] === '\\' ? '_' : m[0] === "'" ? "''" : whole ? '""' : m.replace(/\\[\s\S]/g, '_')
	);

/** With what `$(…)` puts there as one word. */
function flat(text: string): string {
	for (let last = ''; last !== text;) {
		last = text;
		text = text.replace(/\$\([^()]*\)/g, '_');
	}
	return text;
}

/**
 * Whether fish refuses a command that bash runs.
 *
 * @param command - The command, of one line or several.
 *
 * @example
 * needsBash('(cd api && make)') // true
 * needsBash("ssh web 'for f in *; do echo $f; done'") // false: the other machine reads it
 */
export function needsBash(command: string): boolean {
	const outside = flat(bared(command, true));
	return SHAPE.some((r) => r.test(outside)) || INSIDE.some((r) => r.test(bared(command, false)));
}

/**
 * Whether a command only sets something for the ones after it, which a
 * shell of its own would forget.
 *
 * @param command - The command.
 */
export const setsUp = (command: string): boolean =>
	/^(?:[A-Za-z_]\w*=\S*\s*)+$/.test(flat(bared(command, true)));

/**
 * A command for bash, as fish takes it.
 *
 * @param command - The command.
 * @returns `bash -c '…'`, quoted by fish's rules.
 */
export const inBash = (command: string): string =>
	`bash -c '${command.replace(/[\\']/g, (c) => `\\${c}`)}'`;

/**
 * What you have to fill in before a command can run.
 *
 * @param command - The command.
 * @returns The first such place with its brackets (`<host>`); null for none.
 */
export function blankIn(command: string): string | null {
	const bare = command.replace(/'[^']*'/g, "''");
	const found =
		/(?:^|[\s=/@:])(<[A-Za-z][\w .-]*>)(?=$|[\s/:@])/.exec(bare) ??
		// NOTE: all there is between the quotes, as in `-m "<subject>"`
		/"(<[A-Za-z][\w .-]*>)"/.exec(bare);
	return found && !/<<|<\s/.test(found[0]) ? found[1] : null;
}
