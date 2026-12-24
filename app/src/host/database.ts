/** A key-value store in the browser. */
export class Database {
  #open: Promise<IDBDatabase> | undefined;

  constructor(
    private readonly name: string,
    private readonly stores: readonly string[],
  ) {}

  #database() {
    this.#open ??= new Promise((resolve, reject) => {
      const request = indexedDB.open(this.name, 1);
      request.onupgradeneeded = () => this.stores.forEach((store) => request.result.createObjectStore(store));
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    return this.#open;
  }

  async #run<T>(store: string, mode: IDBTransactionMode, action: (store: IDBObjectStore) => IDBRequest<T> | void) {
    const database = await this.#database();
    return new Promise<T>((resolve, reject) => {
      const transaction = database.transaction(store, mode);
      const request = action(transaction.objectStore(store));
      transaction.oncomplete = () => resolve((request ? request.result : undefined) as T);
      transaction.onerror = transaction.onabort = () => reject(transaction.error);
    });
  }

  get<T>(store: string, key: string) {
    return this.#run<T | undefined>(store, 'readonly', (s) => s.get(key));
  }

  /** Values whose keys start with `prefix`, by the rest of their key. */
  async within<T>(store: string, prefix: string): Promise<Record<string, T>> {
    const range = IDBKeyRange.bound(prefix, prefix + '\uffff');
    const keys = await this.#run<IDBValidKey[]>(store, 'readonly', (s) => s.getAllKeys(range));
    const values = await this.#run<T[]>(store, 'readonly', (s) => s.getAll(range));
    return Object.fromEntries(keys.map((key, i) => [String(key).slice(prefix.length), values[i]!]));
  }

  set(store: string, entries: Record<string, unknown>) {
    return this.#run<void>(store, 'readwrite', (s) => {
      for (const [key, value] of Object.entries(entries)) s.put(value, key);
    });
  }

  remove(store: string, key: string) {
    return this.#run<void>(store, 'readwrite', (s) => void s.delete(key));
  }

  removeWithin(store: string, prefix: string) {
    return this.#run<void>(store, 'readwrite', (s) => void s.delete(IDBKeyRange.bound(prefix, prefix + '\uffff')));
  }
}
