/** The font file that a person added, kept on this device. It is too large for the preferences. */
const DATABASE = "mirno";
const STORE = "fonts";
const KEY = "code";

function answer<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error("The storage gave no reason."));
  });
}

async function within<T>(
  mode: IDBTransactionMode,
  act: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T> {
  const opening = indexedDB.open(DATABASE, 1);
  opening.onupgradeneeded = () => opening.result.createObjectStore(STORE);
  const database = await answer(opening);
  try {
    const transaction = database.transaction(STORE, mode);
    const result = await answer(act(transaction.objectStore(STORE)));
    if (mode === "readwrite")
      // Only then is it on the disk. A full disk is reported here, not before.
      await new Promise<void>((resolve, reject) => {
        transaction.oncomplete = () => resolve();
        transaction.onabort = () => reject(transaction.error ?? new Error("Nothing was kept."));
      });
    return result;
  } finally {
    database.close();
  }
}

export const ownFontStore = {
  read: async (): Promise<ArrayBuffer | null> => {
    const kept: unknown = await within("readonly", (store) => store.get(KEY));
    return kept instanceof ArrayBuffer ? kept : null;
  },
  write: (data: ArrayBuffer) => within("readwrite", (store) => store.put(data, KEY)),
  remove: () => within("readwrite", (store) => store.delete(KEY)),
};
