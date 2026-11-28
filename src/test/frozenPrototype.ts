/**
 * Runs `fn` as the desktop webview would: `Object.prototype` frozen, so assigning a key it already
 * has (`constructor`, `toString`, `__proto__`...) on a plain object throws. A real freeze cannot
 * be undone, so this makes those two properties read-only for the length of `fn` and puts them
 * back after; an `Object.prototype` assignment elsewhere in the code under test fails the same way.
 */
/** The value stored under `key` on `object` itself (not inherited), whatever the key is called. */
export const ownValue = (object: object, key: string): unknown =>
  Object.getOwnPropertyDescriptor(object, key)?.value;

export function withFrozenPrototype<T>(fn: () => T): T {
  const keys = ['constructor', 'toString', 'valueOf', 'hasOwnProperty'] as const;
  const saved = keys.map((key) => [key, Object.getOwnPropertyDescriptor(Object.prototype, key)]);
  for (const key of keys) {
    const value: unknown = Reflect.get(Object.prototype, key);
    Object.defineProperty(Object.prototype, key, {
      value,
      writable: false,
      configurable: true,
      enumerable: false,
    });
  }
  try {
    return fn();
  } finally {
    for (const [key, descriptor] of saved) {
      if (typeof key === 'string' && descriptor)
        Object.defineProperty(Object.prototype, key, descriptor);
    }
  }
}
