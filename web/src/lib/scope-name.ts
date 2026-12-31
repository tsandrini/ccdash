// What every page is narrowed to, in words. Reactive where it is read.

import { live } from './live/store.svelte';
import { scope } from './scope.svelte';

const few = (names: string[], many: string) =>
	names.length > 1 ? `${names.length} ${many}` : (names[0] ?? '');

/** The workspaces every page shows: one by its name, several by how many;
 * empty for all of them. */
export const scopeWorkspaces = (): string =>
	few(
		scope.current.ws.map((id) => live.wsName(id)),
		'workspaces'
	);

/** The machines every page shows, in the same way. */
export const scopeHosts = (): string => few(scope.current.hosts, 'machines');

/** What every page is narrowed to: "acme · desk"; empty for everything. */
export const scopeName = (): string =>
	[scopeWorkspaces(), scopeHosts()].filter(Boolean).join(' · ');

/** The same with every name: "acme and lab, on desk and lap". */
export function scopeNames(): string {
	const list = (names: string[]) => names.join(', ').replace(/, ([^,]*)$/, ' and $1');
	const { ws, hosts } = scope.current;
	return [list(ws.map((id) => live.wsName(id))), hosts.length ? `on ${list(hosts)}` : '']
		.filter(Boolean)
		.join(', ');
}
