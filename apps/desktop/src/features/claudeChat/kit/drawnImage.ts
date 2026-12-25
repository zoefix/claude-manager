/** The image at `url`, decoded as this window draws it; null for one it cannot draw. */
export async function drawnImage(url: string): Promise<HTMLImageElement | null> {
  const image = new Image();
  image.src = url;
  // An engine that cannot try says nothing against it.
  if (typeof image.decode !== 'function') return image;
  try {
    await image.decode();
    return image;
  } catch {
    return null;
  }
}
