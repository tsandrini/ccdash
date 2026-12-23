// The way from a page's content into the message being written on it: what
// the chat shows can put a file there (a video's still) without knowing the
// field. The session's page makes one (`providePromptFiles`), the composer
// says how it takes a file, the pieces of the chat ask for it
// (`usePromptFiles`).

import { getContext, setContext } from 'svelte';

/** Takes a file into the message; answers why not, or null once it has. */
export type TakeFile = (file: File) => string | null;

export class PromptFiles {
	/** Null while no message is written here that takes files. */
	take = $state.raw<TakeFile | null>(null);
}

const KEY = Symbol('prompt-files');

export const providePromptFiles = () => setContext(KEY, new PromptFiles());
/** The page's, or undefined where nothing is written. */
export const usePromptFiles = () => getContext<PromptFiles | undefined>(KEY);
