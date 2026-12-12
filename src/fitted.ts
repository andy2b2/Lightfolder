/**
 * Where a picture of this width and height lies in a square of `side`
 * pixels, fitted inside it and centred, as a thumbnail is. In whole pixels.
 * The same sums the moving picture uses, so a film lands on its still.
 */
export function fittedInSquare(
  width: number,
  height: number,
  side: number,
): { left: number; top: number; width: number; height: number } {
  const long = Math.max(width, height);
  const across = Math.max(1, Math.round((side * width) / long));
  const down = Math.max(1, Math.round((side * height) / long));
  return {
    left: Math.round((side - across) / 2),
    top: Math.round((side - down) / 2),
    width: across,
    height: down,
  };
}
