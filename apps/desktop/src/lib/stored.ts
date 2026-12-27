/** One preference as it is kept: its key, what its text means and how it is written. */
export interface Stored<T> {
  readonly key: string;
  read(): T;
  write(value: T): void;
}

/** `text` gives null for a value that is not kept, such as the usual one. */
export function stored<T>(
  key: string,
  parse: (raw: string | null) => T,
  text: (value: T) => string | null,
): Stored<T> {
  return {
    key,
    read: () => {
      try {
        return parse(localStorage.getItem(key));
      } catch {
        return parse(null);
      }
    },
    write: (value) => {
      const written = text(value);
      try {
        if (written === null) localStorage.removeItem(key);
        else localStorage.setItem(key, written);
      } catch {
        // Storage can be unavailable or full. Preferences then last for this session only.
      }
    },
  };
}

export const text = (key: string): Stored<string | null> =>
  stored<string | null>(
    key,
    (raw) => raw,
    (value) => value,
  );

/** Something that is off until a person turns it on. */
export const flag = (key: string): Stored<boolean> =>
  stored(
    key,
    (raw) => raw === "yes",
    (on) => (on ? "yes" : null),
  );

/** One of a few words. Anything else that was stored counts as the first of them. */
export const word = <const T extends string>(key: string, usual: T, ...others: T[]): Stored<T> =>
  stored(
    key,
    (raw) => others.find((other) => other === raw) ?? usual,
    (value) => value,
  );
