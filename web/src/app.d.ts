// See https://svelte.dev/docs/kit/types#app.d.ts
// for information about these interfaces
declare global {
	namespace App {
		// interface Error {}
		// interface Locals {}
		// interface PageData {}
		interface PageState {
			/** The file open in the lightbox (`components/app/Lightbox.svelte`). */
			lightbox?: string;
		}
		// interface Platform {}
	}
}

export {};
