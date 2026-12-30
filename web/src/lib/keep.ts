// Larger things this browser keeps, by a name: a database of its own, since
// `localStorage` holds five megabytes for everything. Where it is refused (a
// private window) nothing is kept, and nothing breaks.

const STORE = 'kept';
let opening: Promise<IDBDatabase | null> | null = null;

const open = () =>
	(opening ??= new Promise((done) => {
		try {
			const asked = indexedDB.open('ccdash', 1);
			asked.onupgradeneeded = () => asked.result.createObjectStore(STORE);
			asked.onsuccess = () => done(asked.result);
			asked.onerror = () => done(null);
			asked.onblocked = () => done(null);
		} catch {
			done(null);
		}
	}));

async function ask<T>(
	mode: IDBTransactionMode,
	what: (store: IDBObjectStore) => IDBRequest<T>
): Promise<T | null> {
	const db = await open();
	if (!db) return null;
	return new Promise((done) => {
		try {
			const asked = what(db.transaction(STORE, mode).objectStore(STORE));
			asked.onsuccess = () => done(asked.result);
			asked.onerror = () => done(null);
		} catch {
			done(null);
		}
	});
}

/** What is kept under `name`; null when nothing is. */
export const recallKept = async <T>(name: string): Promise<T | null> =>
	(await ask<T>('readonly', (s) => s.get(name))) ?? null;
/** Keeps `value` under `name`, in the place of what was there. */
export const keep = (name: string, value: unknown) => ask('readwrite', (s) => s.put(value, name));
/** Every name that starts with `start`. */
export const keptNames = async (start: string): Promise<string[]> =>
	((await ask('readonly', (s) => s.getAllKeys())) ?? [])
		.map(String)
		.filter((n) => n.startsWith(start));
export const forget = (name: string) => ask('readwrite', (s) => s.delete(name));
