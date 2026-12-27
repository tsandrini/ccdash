// See https://svelte.dev/docs/kit/types#app.d.ts
// for information about these interfaces
declare global {
	/** What the tab's title starts with in a dev server of `just live`
	 * (`vite.config.ts`: a mark, the checkout, the data); empty in every
	 * other server and in the build. */
	const __CCDASH_LIVE__: string;

	namespace App {
		// interface Error {}
		// interface Locals {}
		// interface PageData {}
		interface PageState {
			/** The file open in the lightbox (`components/app/Lightbox.svelte`). */
			lightbox?: string;
			/** The phone's sheet of areas is open (`components/shell/MoreSheet.svelte`). */
			more?: boolean;
			/** A subagent has the page, and its session's chat is the entry
			 * before (`lib/agent-run.svelte.ts`). */
			enlarged?: boolean;
		}
		// interface Platform {}
	}
}

export {};
