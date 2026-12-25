/**
 * Runs what shares a key one after the other, in the order it came; what goes by another key does
 * not wait for it.
 */
export function oneAtATime<K extends object>() {
  const last = new WeakMap<K, Promise<unknown>>();
  return <T>(key: K, task: () => Promise<T>): Promise<T> => {
    const done = (last.get(key) ?? Promise.resolve()).then(task);
    last.set(
      key,
      done.catch(() => null),
    );
    return done;
  };
}
