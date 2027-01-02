// The way from a page to the setting of what is behind it.

import WallpaperIcon from '@lucide/svelte/icons/wallpaper';
import { goto } from '$app/navigation';
import type { MenuItem } from './menu';

/** The Actions entry that opens Settings › Appearance at the background. */
export const backgroundItem = (): MenuItem => ({
	id: 'background',
	label: 'Background…',
	icon: WallpaperIcon,
	run: () => goto('/settings/appearance#appearance.background')
});
