// What a token may do, as the hub defines it: the permissions and the
// presets are built into the panel from the hub's own list
// (`api/permissions.json`, written by `cargo test api`).

import generated from './api/permissions.json' with { type: 'json' };
import type { Hint, Permission, Preset } from './api/types';

/** A permission as the catalogue lists it. */
export type PermissionInfo = { code: Permission; description: string; hint: Hint | null };
/** A preset with the permissions it holds now. */
export type PresetInfo = { name: Preset; label: string; description: string; codes: Permission[] };

const catalogue = generated as unknown as {
	permissions: PermissionInfo[];
	presets: PresetInfo[];
};

/** Every permission, in the hub's order. */
export const PERMISSIONS = catalogue.permissions;
/** Every preset, in the order they are offered. */
export const PRESETS = catalogue.presets;

/**
 * What a token is granted, in a word or two.
 *
 * @param token - Its preset, or null with the permissions of its own set.
 * @returns The preset's name as the panel calls it, or how many
 *   permissions the token's own set holds.
 *
 * @example
 * grantLabel({ preset: 'read-only', codes: [] }) // 'Read-only'
 * grantLabel({ preset: null, codes: ['sessions:read'] }) // '1 permission'
 */
export function grantLabel(token: { preset: Preset | null; codes: Permission[] }): string {
	const preset = PRESETS.find((p) => p.name === token.preset);
	if (preset) return preset.label;
	return token.codes.length === 1 ? '1 permission' : `${token.codes.length} permissions`;
}

/** How long a new key may be given to live, in days; 0 is until it is revoked. */
export const KEY_LIVES: { days: number; label: string }[] = [
	{ days: 1, label: 'A day' },
	{ days: 7, label: 'A week' },
	{ days: 30, label: '30 days' },
	{ days: 90, label: '90 days' },
	{ days: 365, label: 'A year' },
	{ days: 0, label: 'Until revoked' }
];
