const search = () =>
  new URLSearchParams(
    import.meta.env.DEV && typeof window !== 'undefined' ? window.location.search : '',
  );

/** The preview's address names `name`, with or without a value. */
export const hasFlag = (name: string) => search().has(name);

/** The scene the preview's address asks for by `name`, where it is one of those `known`. */
export function fromUrl<T extends string>(name: string, known: readonly T[]): T | null {
  const value = search().get(name);
  return known.find((each) => each === value) ?? null;
}
