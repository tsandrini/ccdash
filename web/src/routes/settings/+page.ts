// `/settings` opens its first section.
import { redirect } from '@sveltejs/kit';
import { SECTIONS } from '#lib/settings.js';
import type { PageLoad } from './$types';

export const load: PageLoad = ({ url }) => {
	redirect(307, `/settings/${SECTIONS[0][0]}${url.search}`);
};
