// Past sessions had a page of their own: its links lead to the session, or
// to the list.
import { redirect } from '@sveltejs/kit';

export function load({ url }: { url: URL }) {
	const id = url.searchParams.get('id');
	redirect(307, id ? `/sessions/${encodeURIComponent(id)}` : '/sessions');
}
