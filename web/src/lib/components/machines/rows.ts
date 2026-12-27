import type { FilesLabel } from '#lib/machine-files.js';

/** A machine in a form that makes something on several of them. */
export type CheckRow = {
	host: string;
	/** Where it is there, or would be. */
	path: string | null;
	/** It has it afterwards. */
	on: boolean;
	/** There is nothing to choose. */
	fixed: boolean;
	/** It waits for the owner's word. */
	asks: boolean;
	text: string;
	/** Whether the workspace sync carries its files; none where the hub does not sync. */
	files: FilesLabel | null;
};
